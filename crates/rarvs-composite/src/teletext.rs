//! 受像機の文字放送 (JTES) 受信機: VBI のデータラインを読んで、選んだ番組・ページを画面に重ねる。
//!
//! パケットの組み立て・番組選択・8 単位符号の解釈は [`rarvs_jtes::program::Receiver`]。ここでは
//! ユニットスクリーン (248 × 204、1/256 単位) を画面の中央に写し、16 ドットの漢字 ROM (jiskan16) か、
//! 選んだ書体 ([`TeletextDecoder::set_font`]) で文字を描く。

use std::sync::Arc;

use rarvs_jtes::code::{self, Cell, Glyph, Rect, Screen};
use rarvs_jtes::{drcs, mosaic};
use rarvs_osd::cell::CellFont;
use rarvs_osd::face::Mask;

use crate::frame::RgbaFrame;

/// ユニットスクリーンが占める割合 (縦は画面の高さ、横は 4:3 の画面幅に対して)。
/// 248:204 の画面を、文字の縦横比が崩れないよう 4:3 の画面の内側に置く
const HEIGHT_FRACTION: f32 = 0.86;
const WIDTH_FRACTION: f32 = HEIGHT_FRACTION * (code::SCREEN_W as f32 / code::SCREEN_H as f32) / (4.0 / 3.0);

/// スーパーの画面で背景色が半輝度白 (CMLA 15) の部分は、塗らずに映像を暗くして見せる (シャドー表示。
/// 告示 別表第二十九号 2(2)・3)。告示は暗さを決めていない。TU-TX100 の録画では画素値が 2〜4 割に下がった
const SHADOW: u8 = 15;
const SHADOW_LEVEL: f32 = 0.3;

/// 文字発生器 (漢字 ROM) の書体の名前
pub const ROM_FONT: &str = "jiskan16";

/// 処理待ちの単位 0.1 秒のフィールド数 (59.94 フィールド/秒)
const FIELDS_PER_TICK: u32 = 6;

#[derive(Default)]
pub struct TeletextDecoder {
    pub receiver: rarvs_jtes::program::Receiver,
    /// 読んだ直前の帰線 (同じフィールドを 2 回読まない)
    pub(crate) last: Option<i64>,
    /// 表示する画面 (受信機の版が変わったときだけ組み立て直す)
    screen: Option<(u64, Screen)>,
    /// 表示中のページの内容 ([`rarvs_jtes::program::Receiver::epoch`]) と、それを受けてからのフィールド数
    epoch: u64,
    fields: u32,
    /// 処理待ち (TIME 02/0) の途中なら、次に画面が変わる時刻 [0.1 秒]
    resumes_at: Option<u32>,
    font: CellFont,
}

impl TeletextDecoder {
    pub fn reset(&mut self) {
        self.receiver.reset();
        self.last = None;
        self.screen = None;
        self.resumes_at = None;
    }

    /// 1 フィールドぶんのパケット (ラインの順) を入れる
    pub fn feed(&mut self, packets: impl IntoIterator<Item = (rarvs_jtes::Packet, usize)>) {
        for (p, n) in packets {
            self.receiver.feed(&p, n);
        }
        // フィールドごとに 1 回呼ばれるので、その回数で時間を測る
        if self.epoch != self.receiver.epoch() {
            self.epoch = self.receiver.epoch();
            self.fields = 0;
        } else {
            self.fields = self.fields.saturating_add(1);
        }
        let now = self.fields / FIELDS_PER_TICK;
        let v = self.receiver.version();
        if self.screen.as_ref().is_none_or(|(k, _)| *k != v) || self.resumes_at.is_some_and(|t| t <= now) {
            let (s, next) = self.receiver.screen_at(now).unwrap_or_else(|| (self.receiver.waiting_screen(), None));
            self.screen = Some((v, s));
            self.resumes_at = next;
        }
    }

    /// 文字の書体 ([`rarvs_osd::face::open`] の名前)。[`ROM_FONT`] か、読めないフォントなら漢字 ROM で描く。
    /// 書体にない字、罫線、字幕用符号、外字、モザイクは、書体によらない
    pub fn set_font(&mut self, name: &str) {
        if self.font.name() != Some(name) {
            self.font = CellFont::open(name, ROM_FONT);
        }
    }

    pub fn font(&self) -> &CellFont {
        &self.font
    }

    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref().map(|(_, s)| s)
    }

    /// 画面に描く。`field_index` はフラッシング (1 秒周期、明滅 1:1) の位相に使う
    pub fn render(&self, frame: &mut RgbaFrame, field_index: u64) {
        if let Some(s) = self.screen() {
            render_screen(s, frame, field_index, &self.font);
        }
    }
}

/// ユニットスクリーン座標 → 画素
struct Map {
    x0: f32,
    y0: f32,
    sx: f32,
    sy: f32,
}

impl Map {
    fn new(frame: &RgbaFrame) -> Self {
        let (w, h) = (frame.width as f32, frame.height as f32);
        let sx = w * WIDTH_FRACTION / code::SCREEN_W as f32;
        let sy = h * HEIGHT_FRACTION / code::SCREEN_H as f32;
        Map { x0: (w - sx * code::SCREEN_W as f32) / 2.0, y0: (h - sy * code::SCREEN_H as f32) / 2.0, sx, sy }
    }

    /// 矩形 (1/256 単位、小数可) → 画素の範囲 [x0, x1) × [y0, y1)
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> (usize, usize, usize, usize) {
        let px = |u: f32| (self.x0 + u * self.sx).round().max(0.0) as usize;
        let py = |u: f32| (self.y0 + u * self.sy).round().max(0.0) as usize;
        (px(x), py(y), px(x + w), py(y + h))
    }
}

fn fill(frame: &mut RgbaFrame, (x0, y0, x1, y1): (usize, usize, usize, usize), rgb: [u8; 3]) {
    let (fw, fh) = (frame.width, frame.height);
    for y in y0..y1.min(fh) {
        let row = &mut frame.data[y * fw * 4..(y + 1) * fw * 4];
        for x in x0..x1.min(fw) {
            row[x * 4..x * 4 + 3].copy_from_slice(&rgb);
        }
    }
}

/// ユニットスクリーンを `frame` に重ねる
pub fn render_screen(s: &Screen, frame: &mut RgbaFrame, field_index: u64, font: &CellFont) {
    let m = Map::new(frame);
    // ラスタ (スーパーでなければ画面全体を塗る)
    if !s.superimpose {
        let w = code::SCREEN_W as f32;
        if let Some(c) = code::cmla_rgb(s.header_raster) {
            fill(frame, m.rect(0.0, 0.0, w, code::HEADER_H as f32), c);
        }
        if let Some(c) = code::cmla_rgb(s.raster) {
            fill(frame, m.rect(0.0, code::HEADER_H as f32, w, (code::SCREEN_H - code::HEADER_H) as f32), c);
        }
    }
    // 文字の面。書いた順に色 (CMLA) を重ね、最後まで透明の画素にはラスタか映像がそのまま見える
    let (x0, y0, x1, y1) = m.rect(0.0, 0.0, code::SCREEN_W as f32, code::SCREEN_H as f32);
    let (x1, y1) = (x1.min(frame.width), y1.min(frame.height));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let mut plane = Plane { x0, y0, w: x1 - x0, h: y1 - y0, dots: vec![Dot::solid(code::TRANSPARENT); (x1 - x0) * (y1 - y0)] };
    // フラッシングは 1 秒周期で明 (前半) と滅 (後半)
    let dark = (field_index / 30) % 2 == 1;
    for (i, c) in s.cells.iter().enumerate() {
        // 後から書いた区画に隠れる部分は描かない
        for part in s.visible(i) {
            draw_cell(&mut plane, &m, s, c, part, dark, font);
        }
    }
    let palette: Vec<Option<[u8; 3]>> = (0..16).map(code::cmla_rgb).collect();
    // スーパーでは前景色の半輝度白を使わない (別記第11 注) ので、前景と背景は区別しない
    let shown = |c: u8, picture: [u8; 3]| {
        if s.superimpose && c == SHADOW {
            picture.map(|v| (v as f32 * SHADOW_LEVEL).round() as u8)
        } else {
            palette[c as usize & 15].unwrap_or(picture)
        }
    };
    for (y, row) in plane.dots.chunks_exact(plane.w).enumerate() {
        for (x, d) in row.iter().enumerate() {
            let o = ((y0 + y) * frame.width + x0 + x) * 4;
            let px = &mut frame.data[o..o + 3];
            let picture = [px[0], px[1], px[2]];
            let under = shown(d.under, picture);
            if d.over == d.under {
                px.copy_from_slice(&under);
                continue;
            }
            let over = shown(d.over, picture);
            for k in 0..3 {
                px[k] = (under[k] as f32 + (over[k] as f32 - under[k] as f32) * d.cover).round() as u8;
            }
        }
    }
}

/// 1 画素の色 (CMLA)。なめらかな書体の輪郭では、`under` の上に `over` を割合 `cover` で重ねる
#[derive(Clone, Copy)]
struct Dot {
    under: u8,
    over: u8,
    cover: f32,
}

impl Dot {
    fn solid(color: u8) -> Dot {
        Dot { under: color, over: color, cover: 0.0 }
    }

    /// 混ざった色の、割合の多い方
    fn main(self) -> u8 {
        if self.cover >= 0.5 { self.over } else { self.under }
    }
}

/// ユニットスクリーンが占める画素の範囲の色 (CMLA)
struct Plane {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    dots: Vec<Dot>,
}

/// 画素に写した字形
enum Dots {
    None,
    Full,
    /// 横 16 ドットの字形 (`rows` の初めの `n` 行) と、それを置く画素の範囲 (左上と大きさ)
    Font { rows: [u16; 24], n: usize, x: usize, y: usize, w: f32, h: f32 },
    /// 選んだ書体の字形と、升の左上の画素
    Smooth { mask: Arc<Mask>, x: i32, y: i32 },
    Mosaic(mosaic::MosaicSet, u8),
    /// 外字と、表示区画の大きさ
    Gaiji(Arc<drcs::Pattern>, (i32, i32)),
}

impl Dots {
    fn new(g: Glyph, m: &Map, s: &Screen, c: &Cell, font: &CellFont) -> Dots {
        match g {
            Glyph::Space => Dots::None,
            Glyph::Full => Dots::Full,
            Glyph::Mosaic(set, code) => Dots::Mosaic(set, code),
            Glyph::Gaiji(i) => Dots::Gaiji(s.gaiji[i].clone(), (c.w, c.h)),
            Glyph::Jis(r, k) => {
                // 字幕用符号は区画いっぱいの 24 行。ほかは 16 × 16 の字形を表示区画の横幅いっぱい、
                // 縦は区画の 2/3 (標準 24 のうち 16) に置き、上下に行間を残す
                let (rows, n) = if let Some(rows) = rarvs_jtes::font::caption_symbol(r, k) {
                    (rows, 24)
                } else if let Some(g) = rarvs_jtes::font::glyph16(r, k) {
                    (std::array::from_fn(|i| g.get(i).copied().unwrap_or(0)), g.len())
                } else {
                    return Dots::None;
                };
                let (cy, ch) = (c.y as f32, c.h as f32);
                let gh = ch * n as f32 / 24.0;
                let (x0, y0, x1, y1) = m.rect(c.x as f32, cy + (ch - gh) / 2.0, c.w as f32, gh);
                let (w, h) = ((x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32);
                // 罫線 (8 区) は、升の端までつながる漢字 ROM の形で描く
                if n == 16 && r != 0x28 {
                    // 中形は標準を横に半分にした区画なので、英数字は半角の字形で描く
                    let medium = (c.w, c.h) == code::Size::Medium.dims();
                    let ch = match code::glyph_char(g) {
                        wide @ '！'..='～' if medium => char::from_u32(wide as u32 - 0xFEE0).unwrap_or(wide),
                        ch => ch,
                    };
                    if let Some(mask) = font.glyph(ch, w, h, if medium { 2.0 * w } else { w }) {
                        return Dots::Smooth { mask, x: x0 as i32, y: y0 as i32 };
                    }
                }
                Dots::Font { rows, n, x: x0, y: y0, w, h }
            }
        }
    }

    /// 画素 (px, py) のうち前景の割合。(u, v) は表示区画の中の位置 (0〜1)
    fn cover(&self, px: usize, py: usize, u: f32, v: f32) -> f32 {
        if let Dots::Smooth { mask, x, y } = self {
            let (col, row) = (px as i32 - x - mask.x, py as i32 - y - mask.y);
            let inside = (0..mask.w as i32).contains(&col) && (0..mask.h as i32).contains(&row);
            return if inside { mask.data[row as usize * mask.w + col as usize] } else { 0.0 };
        }
        f32::from(self.covers(px, py, u, v))
    }

    fn covers(&self, px: usize, py: usize, u: f32, v: f32) -> bool {
        match *self {
            Dots::Smooth { .. } => self.cover(px, py, u, v) >= 0.5,
            Dots::None => false,
            Dots::Full => true,
            Dots::Mosaic(set, code) => mosaic::covers(set, code, u, v),
            Dots::Gaiji(ref p, cell) => p.covers(cell, u, v),
            Dots::Font { ref rows, n, x, y, w, h } => {
                if px < x || py < y {
                    return false;
                }
                let col = (((px - x) as f32 + 0.5) * 16.0 / w) as usize;
                let row = (((py - y) as f32 + 0.5) * n as f32 / h) as usize;
                col < 16 && row < n && rows[row] >> (15 - col) & 1 == 1
            }
        }
    }
}

/// 表示区画 `c` のうち `part` の範囲を描く
fn draw_cell(plane: &mut Plane, m: &Map, s: &Screen, c: &Cell, part: Rect, dark: bool, font: &CellFont) {
    let to_px = |r: Rect| m.rect(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    let (cx0, cy0, cx1, cy1) = to_px(c.rect());
    let (x0, y0, x1, y1) = to_px(part);
    let dots: Vec<Dots> = c.glyphs().map(|g| Dots::new(g, m, s, c, font)).collect();
    // アンダーラインは区画の最下位置、囲みは区画の内側の端。縮小した画面でも消えないよう 1 画素は残す
    let t = code::UNDERLINE_H;
    let inner = to_px(Rect { x: c.x + t, y: c.y + t, w: c.w - 2 * t, h: c.h - 2 * t });
    let (left, top) = (inner.0.max(cx0 + 1), inner.1.max(cy0 + 1));
    let (right, bottom) = (inner.2.min(cx1.saturating_sub(1)), inner.3.min(cy1.saturating_sub(1)));
    let side = |b: u8| c.border & b != 0;
    let line = |px: usize, py: usize| {
        ((c.underline || side(code::BORDER_BOTTOM)) && py >= bottom)
            || (side(code::BORDER_TOP) && py < top)
            || (side(code::BORDER_LEFT) && px < left)
            || (side(code::BORDER_RIGHT) && px >= right)
    };
    let (dw, dh) = ((cx1 - cx0).max(1) as f32, (cy1 - cy0).max(1) as f32);
    for py in y0..y1.min(plane.y0 + plane.h) {
        let v = ((py - cy0) as f32 + 0.5) / dh;
        for px in x0..x1.min(plane.x0 + plane.w) {
            let u = ((px - cx0) as f32 + 0.5) / dw;
            let cover = if line(px, py) {
                1.0
            } else if !c.separated || mosaic::separated(u, v) {
                dots.iter().map(|d| d.cover(px, py, u, v)).fold(0.0, f32::max)
            } else {
                0.0
            };
            let dot = &mut plane.dots[(py - plane.y0) * plane.w + px - plane.x0];
            // 塗り残しが見えないくらいの端数は、丸める
            if !(0.01..0.99).contains(&cover) {
                if let Some(color) = c.paint(cover >= 0.5, u, v, dark) {
                    *dot = Dot::solid(color);
                }
                continue;
            }
            // 書き込まない側には、前の表示が残る
            let old = dot.main();
            let (under, over) = (c.paint(false, u, v, dark), c.paint(true, u, v, dark));
            if under.is_some() || over.is_some() {
                *dot = Dot { under: under.unwrap_or(old), over: over.unwrap_or(old), cover };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_page_onto_frame() {
        let mut rx = rarvs_jtes::program::Receiver::default();
        let spec = rarvs_jtes::program::ProgramSpec {
            magazine: 1,
            number: 100,
            superimpose: false,
            pages: vec![rarvs_jtes::program::PageSpec { number: 1, header: "H".into(), body: "{red}亜".into() }],
        };
        for (k, p) in rarvs_jtes::program::cycle(&spec, 60).into_iter().enumerate() {
            rx.feed(&rarvs_jtes::Packet { continuity: (k % 16) as u8, ..p }, 0);
        }
        let mut t = TeletextDecoder { receiver: rx, ..Default::default() };
        t.feed([]);
        let mut f = RgbaFrame::new(640, 480);
        t.render(&mut f, 0);
        let px = |x: usize, y: usize| [f.data[(y * 640 + x) * 4], f.data[(y * 640 + x) * 4 + 1], f.data[(y * 640 + x) * 4 + 2]];
        // ラスタは半輝度の青、画面の外は元のまま
        assert_eq!(px(320, 400), [0, 0, 128]);
        assert_eq!(px(5, 5), [0, 0, 0]);
        // 本文 1 字目 (左上) のあたりに赤い点がある
        let m = Map::new(&f);
        let (x0, y0, x1, y1) = m.rect(0.0, 12.0, 16.0, 24.0);
        let red = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| px(x, y) == [255, 0, 0]).count();
        assert!(red > 20, "{red}");
    }

    /// 本文の符号列を 2 倍強の画素の画面に描く
    fn draw(body: &[u8], superimpose: bool) -> (RgbaFrame, Map) {
        let mut s = Screen::new(superimpose);
        code::Decoder::new(&mut s, code::Area::Body).run(body);
        let mut f = RgbaFrame::new(640, 480);
        render_screen(&s, &mut f, 0, &CellFont::default());
        let m = Map::new(&f);
        (f, m)
    }

    /// ユニットスクリーンの点 (画素の中心) の色。y は本文表示領域の上端から
    fn at(f: &RgbaFrame, m: &Map, x: f32, y: f32) -> [u8; 3] {
        let px = (m.x0 + x * m.sx) as usize;
        let py = (m.y0 + (code::HEADER_H as f32 + y) * m.sy) as usize;
        let o = (py * f.width + px) * 4;
        [f.data[o], f.data[o + 1], f.data[o + 2]]
    }

    const RASTER: [u8; 3] = [0, 0, 128];
    const WHITE: [u8; 3] = [255; 3];
    const RED: [u8; 3] = [255, 0, 0];

    #[test]
    fn del_paints_the_whole_cell() {
        // 告示 別表第二十号 2(3): DEL は表示区画をすべて前景色、SP はすべて背景色
        let (f, m) = draw(&[code::BKF + 1, code::DEL, code::COL, 0x57, code::SP], false);
        for (x, y) in [(1.0, 1.0), (15.0, 1.0), (8.0, 12.0), (1.0, 23.0), (15.0, 23.0)] {
            assert_eq!(at(&f, &m, x, y), RED);
            assert_eq!(at(&f, &m, x + 16.0, y), WHITE);
        }
        // 前景色が透明 (COL 04/8) の DEL は、背景色が白でもラスタが見える
        let (f, m) = draw(&[code::COL, 0x48, code::COL, 0x57, code::DEL], false);
        assert_eq!(at(&f, &m, 8.0, 12.0), RASTER);
    }

    #[test]
    fn shadow_dims_the_picture() {
        // 告示 別表第二十九号 2(2): スーパーで背景色が半輝度白なら、映像のレベルを下げて見せる
        let data = [code::COL, 0x5F, code::SP, code::COL, 0x58, code::SP];
        let mut s = Screen::new(true);
        code::Decoder::new(&mut s, code::Area::Body).run(&data);
        let mut f = RgbaFrame::new(640, 480);
        f.data.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&[200, 100, 0, 255]));
        render_screen(&s, &mut f, 0, &CellFont::default());
        let m = Map::new(&f);
        assert_eq!(at(&f, &m, 8.0, 12.0), [60, 30, 0]);
        assert_eq!(at(&f, &m, 24.0, 12.0), [200, 100, 0]);
        // スーパーでなければ半輝度の白で塗る
        let (f, m) = draw(&data, false);
        assert_eq!(at(&f, &m, 8.0, 12.0), [128; 3]);
    }

    #[test]
    fn caption_symbol_fills_the_cell_height() {
        // 告示 別表第二十号 別記第1 注2: 93 区 88 点の 12・13 行目は、4〜15 ドット目の横線
        let (f, m) = draw(&[0x7D, 0x78], false);
        for (x, y, want) in [(3.5, 12.0, WHITE), (14.5, 12.0, WHITE), (2.5, 12.0, RASTER), (15.5, 12.0, RASTER), (8.0, 10.5, RASTER), (4.0, 5.5, WHITE)] {
            assert_eq!(at(&f, &m, x, y), want, "{x} {y}");
        }
    }

    #[test]
    fn underline_and_separation() {
        // 告示 別表第二十号 別記第11 STL: アンダーラインは標準の区画の高さの 1/24 で、区画の最下位置。縦倍でも太さは同じ
        let (f, m) = draw(&[code::STL, code::SP, code::APR, code::APR, code::SZX, 0x41, code::SP], false);
        for (x, bottom) in [(1.0, 24.0), (15.0, 24.0), (8.0, 72.0)] {
            assert_eq!(at(&f, &m, x, bottom - 0.5), WHITE);
            assert_eq!(at(&f, &m, x, bottom - 1.75), RASTER);
        }
        // モザイク A の 5/15 (全面) は、2 × 3 の小素片に分かれて周りに間隔ができる
        let block = [code::ESC, 0x29, 0x32, code::LS1, 0x5F];
        let (solid, m) = draw(&block, false);
        let (split, _) = draw(&[&[code::STL][..], &block].concat(), false);
        for k in 0..6 {
            let (x, y) = (4.0 + 8.0 * (k % 2) as f32, 4.0 + 8.0 * (k / 2) as f32);
            assert_eq!(at(&split, &m, x, y), WHITE);
        }
        for (x, y) in [(8.0, 4.0), (4.0, 8.0), (0.25, 4.0), (4.0, 23.5)] {
            assert_eq!(at(&solid, &m, x, y), WHITE);
            assert_eq!(at(&split, &m, x, y), RASTER);
        }
    }

    #[test]
    fn combined_glyphs_share_one_cell() {
        // 告示 別表第二十号 1(3): モザイク D の 3/15 (左上の三角) と 4/15 (右下の三角) と SP の合成で全面になる
        let (f, m) = draw(&[code::ESC, 0x29, 0x35, code::LS1, 0x3F, 0x4F, code::SP], false);
        for (x, y) in [(2.0, 2.0), (14.0, 22.0), (8.5, 12.5)] {
            assert_eq!(at(&f, &m, x, y), WHITE);
        }
        assert_eq!(at(&f, &m, 24.0, 12.0), RASTER);
    }

    #[test]
    fn remainder_of_an_overwritten_glyph_stays_visible() {
        // 告示 別表第二十号 別記第11 WMM 04/0: 書き込むのは新しい字の表示区画だけ。
        // 赤い 2 倍の DEL の左下に背景が透明の SP を重ねると、そこだけが透明になる
        let data = [code::APS, 0x41, 0x40, code::SZX, 0x45, code::BKF + 1, code::DEL, code::NSZ, code::APS, 0x41, 0x40, code::SP];
        for (superimpose, under) in [(false, RASTER), (true, [0; 3])] {
            let (f, m) = draw(&data, superimpose);
            assert_eq!(at(&f, &m, 8.0, 36.0), under);
            for (x, y) in [(8.0, 12.0), (24.0, 12.0), (24.0, 36.0)] {
                assert_eq!(at(&f, &m, x, y), RED);
            }
        }
    }

    /// 区画の中の点 (x, y) [1/256] の色を 1 刻みで調べ、`color` の範囲 (左, 上, 右, 下) と数を返す
    fn extent(f: &RgbaFrame, m: &Map, w: i32, h: i32, color: [u8; 3]) -> (i32, i32, i32, i32, usize) {
        let hits: Vec<(i32, i32)> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| at(f, m, x as f32 + 0.5, y as f32 + 0.5) == color)
            .collect();
        let (xs, ys) = (hits.iter().map(|p| p.0), hits.iter().map(|p| p.1));
        (xs.clone().min().unwrap(), ys.clone().min().unwrap(), xs.max().unwrap(), ys.max().unwrap(), hits.len())
    }

    #[test]
    fn border_lines() {
        // 告示 別表第二十号 別記第11 HLC: b1 = 次の行 (下)、b2 = 次の字 (右)、b3 = 前の行 (上)、b4 = 前の字 (左)。
        // 線幅は標準の区画の高さの 1/24 = 1
        for (n, want) in [(1, (0, 23, 15, 23, 16)), (2, (15, 0, 15, 23, 24)), (4, (0, 0, 15, 0, 16)), (8, (0, 0, 0, 23, 24)), (15, (0, 0, 15, 23, 76))] {
            let (f, m) = draw(&[code::HLC, 0x40 | n, code::SP], false);
            assert_eq!(extent(&f, &m, 16, 24, WHITE), want, "{n}");
        }
    }

    #[test]
    fn small_area_colours_on_screen() {
        // 告示 別表第二十号 別記第11 MCS の図: DEL の区画の 2 段目の 3 つ目だけを赤にする
        let data = [code::MCS, code::PAPF, 0x46, code::BKF + 1, code::APF, code::BKF + 7, code::DEL, code::MCT];
        let (f, m) = draw(&data, false);
        assert_eq!(extent(&f, &m, 16, 24, RED), (8, 4, 11, 7, 16));
        assert_eq!(extent(&f, &m, 16, 24, WHITE).4, 16 * 24 - 16);
    }

    #[test]
    fn write_modes_leave_the_rest() {
        // 告示 別表第二十号 別記第11 WMM。赤い背景に、モザイク A の 2/1 (左上の升) を重ねる
        let mosaic = [code::ESC, 0x29, 0x32, code::LS1, 0x21];
        let over = |mode: u8, fg: u8| {
            let data = [&[code::COL, 0x51, code::SP, code::APB, code::COL, 0x57, code::COL, fg, code::WMM, mode], &mosaic[..]].concat();
            let (f, m) = draw(&data, false);
            (at(&f, &m, 4.0, 4.0), at(&f, &m, 12.0, 20.0))
        };
        let dim_red = [128, 0, 0];
        assert_eq!(over(0x40, 0x49), (dim_red, WHITE));
        assert_eq!(over(0x44, 0x49), (dim_red, RED));
        assert_eq!(over(0x45, 0x49), (RED, WHITE));
        // 前景が透明なら、その部分だけ下の表示が消えてラスタになる
        assert_eq!(over(0x44, 0x48), (RASTER, RED));
    }

    #[test]
    fn waiting_page_changes_with_time() {
        // 告示 別表第二十号 別記第11 TIME 02/0: 0.5 秒待ってから DEL を表示する
        use rarvs_jtes::group::{self, DataGroup};
        use rarvs_jtes::program::{PageSpec, ProgramSpec, Receiver, UNIT_BODY};
        let page = PageSpec { number: 1, header: String::new(), body: String::new() };
        let spec = ProgramSpec { magazine: 1, number: 100, superimpose: false, pages: vec![page] };
        // ページデータヘッダは送出側が作ったものを使い、本文だけを差し替える
        let mut t = TeletextDecoder::default();
        let sent = rarvs_jtes::program::cycle(&spec, 60);
        let start = sent.iter().rposition(|p| p.crc_section_start && p.data[0] == group::SOH).unwrap();
        let header = sent[start].data[7..7 + 12].to_vec();
        let units = vec![group::data_unit(UNIT_BODY, &[code::TIME, 0x20, 0x45, code::DEL])];
        t.receiver = Receiver::default();
        let packets: Vec<_> = DataGroup { id: group::GROUP_PROGRAM, header, units, end: group::EOT }
            .blocks()
            .into_iter()
            .enumerate()
            .map(|(k, (data, start))| {
                let empty = rarvs_jtes::Packet::empty(rarvs_jtes::Service::Mode1, k as u8);
                (rarvs_jtes::Packet { data, crc_section_start: start, ..empty }, 0)
            })
            .collect();
        t.feed(packets);
        // 0.5 秒 = 30 フィールド
        for _ in 0..29 {
            t.feed([]);
            assert_eq!(t.screen().unwrap().text(), "");
        }
        t.feed([]);
        assert_eq!(t.screen().unwrap().text(), "█");
    }

    #[test]
    fn chosen_font_draws_the_text() {
        let text = |size: u8| [&[size][..], &code::encode("{white}A亜")].concat();
        let draw = |body: &[u8], font: &str| {
            let mut s = Screen::new(false);
            code::Decoder::new(&mut s, code::Area::Body).run(body);
            let mut f = RgbaFrame::new(640, 480);
            render_screen(&s, &mut f, 0, &CellFont::open(font, ROM_FONT));
            f.data
        };
        for size in [code::NSZ, code::MSZ, code::SSZ] {
            let rom = draw(&text(size), ROM_FONT);
            // 読めないフォントは漢字 ROM で描く
            assert_eq!(draw(&text(size), "no such font.ttf"), rom);
            let fonts = ["rarvs_osd_modern_regular", "rarvs_osd_modern_bold", "jiskan24", "rarvs_osd_modern_half_bold"].map(|n| draw(&text(size), n));
            for (i, f) in fonts.iter().enumerate() {
                assert_ne!(*f, rom, "{i}");
                // 標準と小形の英数字は全角の字形なので、3:5 版と 1:2 版は同じになる
                assert!((i == 3 && size != code::MSZ) || fonts[..i].iter().all(|g| g != f), "{i}");
            }
        }
        // 罫線、モザイク、DEL は書体によらない
        let rules = code::encode("┌─┐");
        assert_eq!(draw(&rules, "rarvs_osd_modern_bold"), draw(&rules, ROM_FONT));
        let shapes = [code::DEL, code::ESC, 0x29, 0x32, code::LS1, 0x21];
        assert_eq!(draw(&shapes, "rarvs_osd_modern_bold"), draw(&shapes, ROM_FONT));
    }

    /// 輪郭の画素は、文字と背景の間の色になる。書込みモードや極性反転でも、ほかの色は混ざらない
    #[test]
    fn smooth_edges_mix_only_two_colours() {
        let body = [&[code::COL, 0x51, code::BKF + 7][..], &code::encode("亜")].concat();
        let mut s = Screen::new(false);
        code::Decoder::new(&mut s, code::Area::Body).run(&body);
        let mut f = RgbaFrame::new(640, 480);
        render_screen(&s, &mut f, 0, &CellFont::open("rarvs_osd_modern_regular", ROM_FONT));
        let m = Map::new(&f);
        let (x0, y0, x1, y1) = m.rect(0.0, code::HEADER_H as f32, 16.0, 24.0);
        let mut mixed = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let o = (y * f.width + x) * 4;
                // 背景は赤 (255, 0, 0)、文字は白
                let [r, g, b] = [f.data[o], f.data[o + 1], f.data[o + 2]];
                assert!(r == 255 && g == b, "{r} {g} {b}");
                mixed += (g > 0 && g < 255) as u32;
            }
        }
        assert!(mixed > 50, "{mixed}");
    }

    #[test]
    fn gaiji_dots_fill_the_cell() {
        // 告示 別表第二十五号 2(5): 16 × 24 の字形の 1 ライン目の左端と、24 ライン目の右端
        let mut bits = [0; 48];
        (bits[0], bits[47]) = (0x80, 0x01);
        let mut ctx = code::Context::default();
        ctx.gaiji.load(drcs::UNIT_DRCS1, &[&[0, 0x73, 0x41, 0x21][..], &bits].concat());
        let mut s = Screen::new(false);
        code::Decoder::new(&mut s, code::Area::Body).run_in(&[code::ESC, 0x28, 0x20, 0x41, 0x21], &mut ctx);
        let mut f = RgbaFrame::new(640, 480);
        render_screen(&s, &mut f, 0, &CellFont::default());
        let m = Map::new(&f);
        assert_eq!(extent(&f, &m, 16, 24, WHITE), (0, 0, 15, 23, 2));
    }
}
