//! 8 単位符号 (告示 別表第十八〜二十号): 本文・ヘッダ文のデータユニットの中身。
//!
//! - 送出側 [`encode`]: 簡易マークアップの文 → 符号列
//! - 受信側 [`Decoder`]: 符号列 → [`Screen`] (ユニットスクリーン上の表示区画の並び)
//!
//! 初期状態 (別表第三十号): G0 = 漢字系、G1 = 英数、G2 = 平仮名、G3 = マクロ、GL = G0 (LS0)、GR = G2 (LS2R)。
//! 前景色は白 (WHF)、背景色は透明 (COL 05/8)、文字の大きさは本文が標準、ヘッダ文が小形。
//!
//! 対応しているもの: 漢字系・英数・平仮名・片仮名集合、モザイク ([`crate::mosaic`])、ノンスペーシングの合成、
//! DRCS・DJCS (外字、[`crate::drcs`])、マクロ、C0 の動作位置制御・CS・CAN・PAPF・APS、
//! C1 の前景色・COL・SSZ/MSZ/NSZ/SZX・FLC・POL・RPC・STL/SPL・MCS/MCT・HLC・CDC・WMM・MACRO・TIME 02/0 (処理待ち)。
//! CSI (書式選択・合成制御)、パレット指定、TIME 02/1 (音ステータス待ち) はパラメタを読み飛ばす。TIME 02/2・02/3 は [`Context::cues`] に残す。

use std::collections::BTreeMap;
use std::sync::Arc;

use encoding_rs::EUC_JP;

use crate::drcs;
use crate::mosaic::MosaicSet;

// ---------------------------------------------------------------- 符号値

pub const NUL: u8 = 0x00;
pub const APB: u8 = 0x08;
pub const APF: u8 = 0x09;
pub const APD: u8 = 0x0A;
pub const APU: u8 = 0x0B;
pub const CS: u8 = 0x0C;
pub const APR: u8 = 0x0D;
pub const LS1: u8 = 0x0E;
pub const LS0: u8 = 0x0F;
pub const PAPF: u8 = 0x16;
pub const CAN: u8 = 0x18;
pub const SS2: u8 = 0x19;
pub const ESC: u8 = 0x1B;
pub const APS: u8 = 0x1C;
pub const SS3: u8 = 0x1D;
pub const SP: u8 = 0x20;
pub const DEL: u8 = 0x7F;
/// 前景色 黒〜白 (BKF〜WHF) は 0x80〜0x87
pub const BKF: u8 = 0x80;
pub const SSZ: u8 = 0x88;
pub const MSZ: u8 = 0x89;
pub const NSZ: u8 = 0x8A;
pub const SZX: u8 = 0x8B;
pub const MCS: u8 = 0x8C;
pub const MCT: u8 = 0x8D;
pub const COL: u8 = 0x90;
pub const FLC: u8 = 0x91;
pub const CDC: u8 = 0x92;
pub const POL: u8 = 0x93;
pub const WMM: u8 = 0x94;
pub const MACRO: u8 = 0x95;
pub const HLC: u8 = 0x97;
pub const RPC: u8 = 0x98;
pub const SPL: u8 = 0x99;
pub const STL: u8 = 0x9A;
pub const CSI: u8 = 0x9B;
pub const TIME: u8 = 0x9D;

/// 色 (カラーマップ下位アドレス CMLA)。0 黒、1〜7 最大輝度の赤緑黄青マゼンタシアン白、8 透明、9〜15 半輝度
pub const TRANSPARENT: u8 = 8;
/// ラスタの既定色 (スーパーでないとき、半輝度の青)
pub const DEFAULT_RASTER: u8 = 12;

/// CMLA の RGB。透明 (8) は None
pub fn cmla_rgb(c: u8) -> Option<[u8; 3]> {
    let c = c & 15;
    if c == TRANSPARENT {
        return None;
    }
    let level = if c < 8 { 255 } else { 128 };
    // 1 赤 2 緑 3 黄 4 青 5 マゼンタ 6 シアン 7 白 (ビット 0 = 赤、1 = 緑、2 = 青)。0 は黒
    let bits = c & 7;
    let ch = |b: u8| if bits >> b & 1 == 1 { level } else { 0 };
    Some([ch(0), ch(1), ch(2)])
}

// ---------------------------------------------------------------- 表示区画の大きさ

/// 文字の大きさ (標準密度の横書、別表第十二号)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Normal,
    Medium,
    Small,
    Wide,
    Tall,
    Double,
    Special1,
    Special2,
    Tiny,
}

impl Size {
    /// (横, 縦) [ユニットスクリーンの 1/256]
    pub fn dims(self) -> (i32, i32) {
        match self {
            Size::Normal => (16, 24),
            Size::Medium => (8, 24),
            Size::Small => (8, 12),
            Size::Wide => (32, 24),
            Size::Tall => (16, 48),
            Size::Double => (32, 48),
            Size::Special1 => (16, 20),
            Size::Special2 => (20, 20),
            Size::Tiny => (4, 4),
        }
    }
}

/// ユニットスクリーン (標準密度) の幅と高さ。座標は左上原点・下向き
pub const SCREEN_W: i32 = 248;
pub const SCREEN_H: i32 = 204;
/// ヘッダ文表示領域の高さ (上端の 12)。本文表示領域はその下の 192
pub const HEADER_H: i32 = 12;

/// 表示領域
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Header,
    Body,
}

impl Area {
    /// (上端, 下端)
    fn span(self) -> (i32, i32) {
        match self {
            Area::Header => (0, HEADER_H),
            Area::Body => (HEADER_H, SCREEN_H),
        }
    }
}

// ---------------------------------------------------------------- 画面

/// 表示区画に描くもの
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// 空白 (背景色だけ)。SP
    Space,
    /// 表示区画をすべて前景色にする。DEL
    Full,
    /// 漢字系集合の区点 (0x21〜0x7E)。英数・平仮名・片仮名もここに写して描く
    Jis(u8, u8),
    /// モザイク (集合と符号)。形は [`crate::mosaic::covers`]
    Mosaic(MosaicSet, u8),
    /// 外字 ([`Screen::gaiji`] の番号)
    Gaiji(usize),
}

/// 表示の機能のうち、着色小区画ごとに指定できるもの (別表第二十号 別記第11 MCS (2))
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr {
    pub fg: u8,
    pub bg: u8,
    /// フラッシング (None = なし、Some(false) = 正相、Some(true) = 逆相)
    pub flash: Option<bool>,
    /// 単純コンシールで隠している
    pub conceal: bool,
}

/// 初期状態 (別表第三十号 8): 前景色 WHF、背景色 COL 05/8、FLC 04/15、CDC 04/15
const INITIAL_ATTR: Attr = Attr { fg: 7, bg: TRANSPARENT, flash: None, conceal: false };

/// 書込みモード (別記第11 WMM)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    /// 04/0: 前景色と背景色の部分を書き込む
    Both,
    /// 04/4: 前景色の部分だけを書き込む
    Foreground,
    /// 04/5: 背景色の部分だけを書き込む
    Background,
}

/// 囲みの辺 (別記第11 HLC のパラメタの b1〜b4)。横書では、次の行 = 下、次の字 = 右、前の行 = 上、前の字 = 左
pub const BORDER_BOTTOM: u8 = 1;
pub const BORDER_RIGHT: u8 = 2;
pub const BORDER_TOP: u8 = 4;
pub const BORDER_LEFT: u8 = 8;

/// ユニットスクリーン上の矩形 (左上と大きさ) [1/256]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    /// `o` に隠れない部分 (最大 4 個の矩形) を `out` に足す
    fn minus(&self, o: &Rect, out: &mut Vec<Rect>) {
        if !self.overlaps(o) {
            out.push(*self);
            return;
        }
        let (r, b) = (self.x + self.w, self.y + self.h);
        let (y0, y1) = (self.y.max(o.y), b.min(o.y + o.h));
        let mut add = |x0: i32, y0: i32, x1: i32, y1: i32| {
            if x0 < x1 && y0 < y1 {
                out.push(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
            }
        };
        add(self.x, self.y, r, y0);
        add(self.x, y0, o.x, y1);
        add(o.x + o.w, y0, r, y1);
        add(self.x, y1, r, b);
    }
}

/// 1 つの表示区画
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// 左上 [1/256]
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub glyph: Glyph,
    /// `glyph` に重ねて合成するノンスペーシングの文字・モザイク
    pub over: Vec<Glyph>,
    /// アンダーライン (区画の最下位置に、大きさによらず [`UNDERLINE_H`] の高さで前景色)
    pub underline: bool,
    /// モザイクの分離化 (合成した後の形に [`crate::mosaic::separated`] の間隔を設ける)
    pub separated: bool,
    /// 囲み (`BORDER_*` の和)。区画の内側の端に [`UNDERLINE_H`] の幅で引く
    pub border: u8,
    /// 反転極性。字形・アンダーライン・囲みの前景と背景を入れ替える
    pub reverse: bool,
    pub write: Write,
    pub attr: Attr,
    /// 着色小区画 ([`TINT`] 四方) ごとの表示の機能。左上から右へ、次に下の段の順。空なら区画全体が `attr`
    pub tint: Vec<Attr>,
}

/// 着色小区画 = 超小形の表示区画の大きさ [1/256] (別表第十二号)
pub const TINT: i32 = 4;

impl Cell {
    pub fn rect(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.w, h: self.h }
    }

    /// 合成する字形のすべて
    pub fn glyphs(&self) -> impl Iterator<Item = Glyph> + '_ {
        std::iter::once(self.glyph).chain(self.over.iter().copied())
    }

    /// 区画の中の位置 (u, v) (0〜1) の表示の機能
    fn attr_at(&self, u: f32, v: f32) -> Attr {
        if self.tint.is_empty() {
            return self.attr;
        }
        let (cols, rows) = (self.w / TINT, self.h / TINT);
        let col = ((u * cols as f32) as i32).clamp(0, cols - 1);
        let row = ((v * rows as f32) as i32).clamp(0, rows - 1);
        self.tint[(row * cols + col) as usize]
    }

    /// 位置 (u, v) に書き込む色 (CMLA)。`on` は字形・アンダーライン・囲みのどれかがあるか、`dark` は正相フラッシングの滅。
    /// None は書き込まない (前の表示が残る)。
    ///
    /// 順序は別表第十六号: アンダーライン、囲み、極性反転、最後に色・コンシール・フラッシング・書込みモード
    pub fn paint(&self, on: bool, u: f32, v: f32, dark: bool) -> Option<u8> {
        let a = self.attr_at(u, v);
        // 単純コンシールは全表示区画を背景色とする (別記第11 CDC (1))
        let on = (on != self.reverse) && !a.conceal;
        // 滅: 文字を背景の色で隠す (別表第十四号 2)
        let lit = on && a.flash.is_none_or(|inverse| dark == inverse);
        match self.write {
            Write::Both => Some(if lit { a.fg } else { a.bg }),
            // 背景を書き込まないので、滅の間は下の表示が見える
            Write::Foreground => lit.then_some(a.fg),
            Write::Background => (!on).then_some(a.bg),
        }
    }
}

/// 漢字の区の最初 (16 区) と最後 (84 区)。1〜8 区の記号・英数字・かなや 92 区の追加記号とは、使える文字の大きさが違う
const KANJI_FIRST: u8 = 0x30;
const KANJI_LAST: u8 = 0x74;

/// アンダーラインの高さと囲みの線幅 [1/256]。**標準の**表示区画の高さ 24 の 1/24 (別表第二十号 別記第11 STL・HLC)
pub const UNDERLINE_H: i32 = 1;

/// 1 ページの表示画面。`cells` は書いた順で、後のものほど手前
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub cells: Vec<Cell>,
    /// スーパー (ラスタが透明でテレビ映像が見える)
    pub superimpose: bool,
    /// ヘッダラスタ色・ラスタ色 (CMLA)
    pub header_raster: u8,
    pub raster: u8,
    /// 表示した外字の字形。表示した後に同じ符号が定義し直されても、表示は変わらない
    pub gaiji: Vec<Arc<drcs::Pattern>>,
}

/// 1 画面の区画の数の上限。背景を書き込まない区画は前の区画を隠さず溜まるので、誤ったデータで際限なく増えないようにする。
/// 超小形で画面を埋めても 62 × 51 = 3,162 個
const MAX_CELLS: usize = 4096;

impl Screen {
    pub fn new(superimpose: bool) -> Self {
        Screen { cells: Vec::new(), superimpose, header_raster: DEFAULT_RASTER, raster: DEFAULT_RASTER, gaiji: Vec::new() }
    }

    fn gaiji_glyph(&mut self, p: &Arc<drcs::Pattern>) -> Glyph {
        let i = self.gaiji.iter().position(|q| q == p).unwrap_or_else(|| {
            self.gaiji.push(p.clone());
            self.gaiji.len() - 1
        });
        Glyph::Gaiji(i)
    }

    fn put(&mut self, c: Cell) {
        if self.cells.len() >= MAX_CELLS {
            return;
        }
        if c.write != Write::Both {
            // 前景か背景だけを書き込む区画は、前の区画を隠しきらない
            self.cells.push(c);
            return;
        }
        // 新しい区画が書き替えるのは自分の表示区画の範囲だけなので、はみ出した前の字は残す
        // (別表第二十号 別記第11 WMM 04/0: 前景色・背景色として指定されている部分を書き込む)。
        // 全体が隠れた区画だけを捨てる
        let new = c.rect();
        self.cells.push(c);
        let mut i = 0;
        while i + 1 < self.cells.len() {
            if self.cells[i].rect().overlaps(&new) && self.visible(i).is_empty() {
                self.cells.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// `cells[i]` のうち、後から書いた区画に隠れない部分。
    /// 後の区画の背景が透明でも、その範囲の前の字は消える (透明の背景を書き込む)。
    /// 前景か背景だけを書き込む区画 (WMM 04/4・04/5) の下は、画素ごとに決まるので隠れないものとして返す
    pub fn visible(&self, i: usize) -> Vec<Rect> {
        let own = self.cells[i].rect();
        let mut parts = vec![own];
        for o in self.cells[i + 1..].iter().filter(|o| o.write == Write::Both).map(Cell::rect).filter(|o| o.overlaps(&own)) {
            let mut left = Vec::with_capacity(parts.len() + 3);
            for p in &parts {
                p.minus(&o, &mut left);
            }
            parts = left;
        }
        parts
    }

    fn clear(&mut self, area: Area) {
        let (top, bottom) = area.span();
        self.cells.retain(|c| c.y + c.h <= top || c.y >= bottom);
    }

    /// 表示される文字を行ごとに並べた文字列 (テスト・GUI 表示用)。コンシールで隠れている字は含めない
    pub fn text(&self) -> String {
        let shown = |c: &&Cell| (c.glyph != Glyph::Space || !c.over.is_empty()) && !c.attr.conceal;
        let mut cells: Vec<&Cell> = self.cells.iter().filter(shown).collect();
        cells.sort_by_key(|c| (c.y + c.h, c.x));
        let mut out = String::new();
        let mut last_base = None;
        for c in cells {
            let base = c.y + c.h;
            if last_base.is_some_and(|b| b != base) {
                out.push('\n');
            }
            last_base = Some(base);
            // スペースと合成したノンスペーシングの字は、その字で表す
            let g = if c.glyph == Glyph::Space { c.over[c.over.len() - 1] } else { c.glyph };
            out.push(glyph_char(g));
        }
        out
    }
}

/// 区点 → Unicode (EUC-JP を通す)。モザイクは ▚、外字は 〓。字幕用符号 (93 区 88〜91 点) は形の近い字
pub fn glyph_char(g: Glyph) -> char {
    match g {
        Glyph::Space => ' ',
        Glyph::Full => '█',
        Glyph::Mosaic(..) => '▚',
        Glyph::Gaiji(_) => '〓',
        Glyph::Jis(0x7D, c @ 0x78..=0x7B) => ['＞', '＜', '♬', '☎'][usize::from(c - 0x78)],
        Glyph::Jis(r, c) => {
            let bytes = [r | 0x80, c | 0x80];
            let (s, _, bad) = EUC_JP.decode(&bytes);
            if bad { '〓' } else { s.chars().next().unwrap_or('〓') }
        }
    }
}

/// Unicode → 区点 (JIS X 0208 にない字は None)
pub fn jis_of(ch: char) -> Option<(u8, u8)> {
    let mut buf = [0u8; 4];
    let (b, _, bad) = EUC_JP.encode(ch.encode_utf8(&mut buf));
    match *b {
        [a, c] if !bad && a >= 0xA1 && c >= 0xA1 => Some((a & 0x7F, c & 0x7F)),
        _ => None,
    }
}

// ---------------------------------------------------------------- 符号集合

/// G0〜G3 に指示する符号集合
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Kanji,
    Alnum,
    Hiragana,
    Katakana,
    Mosaic(MosaicSet),
    /// DRCS-0 (2 バイト)
    Drcs0,
    /// DRCS-1〜15 (1 バイト)
    Drcs(u8),
    Macro,
    /// 未知の終端符号
    Unknown { two_bytes: bool },
}

impl Set {
    fn from_final(f: u8, two_bytes: bool, drcs: bool) -> Set {
        match (two_bytes, drcs, f) {
            (true, false, 0x42) => Set::Kanji,
            (true, true, 0x40) => Set::Drcs0,
            (false, true, 0x41..=0x4F) => Set::Drcs(f & 15),
            // マクロの終端符号は DRCS の分類にあり、02/0 を伴う (別表第十九号 注2 の表、別表第二十号 別記第8)
            (false, true, 0x70) => Set::Macro,
            (false, false, 0x4A) => Set::Alnum,
            (false, false, 0x30) => Set::Hiragana,
            (false, false, 0x31) => Set::Katakana,
            (false, false, _) => MosaicSet::from_final(f).map_or(Set::Unknown { two_bytes }, Set::Mosaic),
            _ => Set::Unknown { two_bytes },
        }
    }

    fn two_bytes(self) -> bool {
        matches!(self, Set::Kanji | Set::Drcs0 | Set::Unknown { two_bytes: true })
    }
}

/// 漢字系集合のノンスペーシング文字: 1 区 13〜18 点 (´ ｀ ¨ ＾ ￣ ＿) と 2 区 94 点 (◯) (別表第二十号 1(3))。
/// 英数集合の ＾ ＿ ｀ ￣ は、同じ形でもスペーシング文字
fn non_spacing_jis(r: u8, c: u8) -> bool {
    matches!((r, c), (0x21, 0x2D..=0x32) | (0x22, 0x7E))
}

/// 平仮名・片仮名集合の 07/7〜07/14 (ゝゞ / ヽヾ、ー。「」、・) の区点
fn kana_tail(katakana: bool, b: u8) -> Option<(u8, u8)> {
    Some(match b {
        0x77 => (0x21, if katakana { 0x33 } else { 0x35 }),
        0x78 => (0x21, if katakana { 0x34 } else { 0x36 }),
        0x79 => (0x21, 0x3C),
        0x7A => (0x21, 0x23),
        0x7B => (0x21, 0x56),
        0x7C => (0x21, 0x57),
        0x7D => (0x21, 0x22),
        0x7E => (0x21, 0x26),
        _ => return None,
    })
}

/// 英数集合の 1 文字 (別記第2) の区点。全角形で描く
fn alnum_jis(b: u8) -> Option<(u8, u8)> {
    let ch = match b {
        0x5C => '￥',
        0x7E => '￣',
        0x22 => '”',
        0x27 => '’',
        0x2D => '－',
        _ => char::from_u32(0xFF01 + (b as u32 - 0x21))?,
    };
    jis_of(ch)
}

// ---------------------------------------------------------------- 送出側

/// 簡易マークアップの文を本文・ヘッダ文のデータユニットデータにする。
///
/// - 改行 → APR (動作位置改行)
/// - `{red}` `{green}` `{yellow}` `{blue}` `{magenta}` `{cyan}` `{white}` `{black}`: 前景色。
///   `{dim-red}` などで半輝度
/// - `{bg:blue}` などで背景色、`{bg:none}` で透明
/// - `{small}` `{medium}` `{normal}` `{wide}` `{tall}` `{double}`: 文字の大きさ
/// - `{flash}` `{/flash}`: フラッシング、`{reverse}` `{/reverse}`: 反転 (POL)
/// - `{conceal}` `{/conceal}`: コンシール (受信側で解除するまで背景色で隠す)
/// - `{cls}`: 画面消去
/// - そのほかの `{...}` はそのまま文字として送る
///
/// 平仮名は GR の平仮名集合 (1 バイト)、ASCII の英数字・記号は英数集合 (LS1 で GL に呼ぶ)、
/// それ以外は漢字系集合 (2 バイト)。JIS X 0208 にない字は〓 (2 区 14 点) にする。
/// 漢字系集合のノンスペーシング文字 (´ ｀ ¨ ＾ ￣ ＿ ◯) は、次の字と重ならないよう SP と合成する
pub fn encode(src: &str) -> Vec<u8> {
    let mut out = Vec::new();
    // GL に呼び出している集合 (true = G1 英数)
    let mut gl_alnum = false;
    let mut rest = src;
    while let Some(ch) = rest.chars().next() {
        if ch == '{'
            && let Some(end) = rest.find('}')
            && let Some(code) = tag(&rest[1..end])
        {
            out.extend_from_slice(&code);
            rest = &rest[end + 1..];
            continue;
        }
        rest = &rest[ch.len_utf8()..];
        match ch {
            '\r' => {}
            '\n' => out.push(APR),
            ' ' => out.push(SP),
            '!'..='~' => {
                if !gl_alnum {
                    out.push(LS1);
                    gl_alnum = true;
                }
                out.push(ch as u8);
            }
            _ => {
                if let Some(b) = hiragana_byte(ch) {
                    out.push(b | 0x80);
                    continue;
                }
                let (r, c) = jis_of(ch).unwrap_or((0x22, 0x2E));
                if gl_alnum {
                    out.push(LS0);
                    gl_alnum = false;
                }
                out.extend_from_slice(&[r, c]);
                if non_spacing_jis(r, c) {
                    out.push(SP);
                }
            }
        }
    }
    out
}

/// 平仮名集合 (別記第3) にある字の符号 (GL 側の値)
fn hiragana_byte(ch: char) -> Option<u8> {
    let (r, c) = jis_of(ch)?;
    if r == 0x24 && c <= 0x73 {
        return Some(c);
    }
    (0x77..=0x7E).find(|&b| kana_tail(false, b) == Some((r, c)))
}

fn tag(name: &str) -> Option<Vec<u8>> {
    const COLORS: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
    let color = |s: &str| -> Option<u8> {
        if let Some(d) = s.strip_prefix("dim-") {
            return COLORS.iter().position(|c| *c == d).filter(|&i| i > 0).map(|i| 8 + i as u8);
        }
        if s == "none" || s == "transparent" {
            return Some(TRANSPARENT);
        }
        COLORS.iter().position(|c| *c == s).map(|i| i as u8)
    };
    Some(match name {
        "small" => vec![SSZ],
        "medium" => vec![MSZ],
        "normal" => vec![NSZ],
        "wide" => vec![SZX, 0x44],
        "tall" => vec![SZX, 0x41],
        "double" => vec![SZX, 0x45],
        "flash" => vec![FLC, 0x40],
        "/flash" => vec![FLC, 0x4F],
        "reverse" => vec![POL, 0x41],
        "/reverse" => vec![POL, 0x40],
        "conceal" => vec![CDC, 0x40],
        "/conceal" => vec![CDC, 0x4F],
        "cls" => vec![CS],
        _ => {
            if let Some(bg) = name.strip_prefix("bg:") {
                vec![COL, 0x50 | color(bg)?]
            } else {
                let c = color(name)?;
                if c < 8 { vec![BKF + c] } else { vec![COL, 0x40 | c] }
            }
        }
    })
}

// ---------------------------------------------------------------- 受信側

/// マクロ文中でマクロ符号を使う入れ子の最大数 (別表第二十号 別記第11 MACRO)。
/// 本文から呼んだマクロは入れ子に数えず、その中の呼び出しを 1 段目とする
const MAX_MACRO_NEST: usize = 8;
/// 1 データユニットで展開するマクロ文の合計の上限 [バイト]。告示の値ではなく、入れ子の深さだけでは
/// 止まらないデータ (自分を何度も呼ぶマクロなど) のための歯止め
const MAX_MACRO_BYTES: usize = 65536;

/// デフォルトマクロ文 (別表第二十号 別記第8)。6/0〜6/15 は G0〜G2 の指示を変え、G3 をマクロ、GL を G0、GR を G2 に戻す。
/// ほかは空白 (NUL と同じで、何もしない)
fn default_macro(code: u8) -> Vec<u8> {
    /// 指示する集合: 漢字系、1 バイトの G セット (終端符号)、DRCS の番号
    enum S {
        K,
        G(u8),
        D(u8),
    }
    use S::*;
    const ALNUM: S = G(0x4A);
    const HIRA: S = G(0x30);
    const KATA: S = G(0x31);
    const MOS_A: S = G(0x32);
    const MOS_B: S = G(0x33);
    const MOS_C: S = G(0x34);
    const MOS_D: S = G(0x35);
    let sets = match code {
        0x60 => [K, ALNUM, HIRA],
        0x61 => [K, KATA, HIRA],
        0x62 => [K, D(1), HIRA],
        0x63 => [MOS_A, MOS_C, MOS_D],
        0x64 => [MOS_A, MOS_B, MOS_D],
        0x65 => [MOS_A, D(1), MOS_D],
        0x66 => [D(1), D(2), D(3)],
        0x67 => [D(4), D(5), D(6)],
        0x68 => [D(7), D(8), D(9)],
        0x69 => [D(10), D(11), D(12)],
        0x6A => [D(13), D(14), D(15)],
        0x6B => [K, D(2), HIRA],
        0x6C => [K, D(3), HIRA],
        0x6D => [K, D(4), HIRA],
        0x6E => [KATA, HIRA, ALNUM],
        0x6F => [ALNUM, MOS_A, D(1)],
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for (g, set) in (0x28..).zip(sets) {
        match set {
            // 漢字系は 3 つの表のどれでも G0 に指示する
            K => out.extend([ESC, 0x24, 0x42]),
            G(f) => out.extend([ESC, g, f]),
            D(n) => out.extend([ESC, g, 0x20, 0x40 | n]),
        }
    }
    out.extend([ESC, 0x2B, 0x20, 0x70, LS0, ESC, 0x7D]);
    out
}

/// 1 ページの中で、データユニットをまたいで続くもの
#[derive(Clone, Debug)]
pub struct Context {
    /// 外字
    pub gaiji: drcs::Table,
    /// コンシールの解除。0 = コンシール状態、1 以上 = 単純コンシールと、その段までの差替コンシールを表示する
    pub reveal: u8,
    /// 定義されたマクロ文。ページデータヘッダでデフォルトに戻る (別表第三十号の 5 宣言データ)
    macros: BTreeMap<u8, Arc<[u8]>>,
    /// ここまでの処理待ち (TIME 02/0) の合計と、復号する時刻の終わり [0.1 秒]
    clock: u32,
    until: u32,
    waiting: bool,
    /// 付加音の開始・停止の指示と、その時刻 [0.1 秒]
    cues: Vec<(u32, Cue)>,
}

/// 付加音への指示 (別表第二十号 別記第11 TIME)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// 02/2: 音番号 (1〜63) の付加音を始める
    Start(u8),
    /// 02/3: 付加音を止める
    Stop,
}

impl Default for Context {
    fn default() -> Self {
        Self::at(u32::MAX)
    }
}

impl Context {
    /// ページの処理を始めてから `until` [0.1 秒] 後までの表示を作る
    pub fn at(until: u32) -> Self {
        Context { gaiji: drcs::Table::default(), reveal: 0, macros: BTreeMap::new(), clock: 0, until, waiting: false, cues: Vec::new() }
    }

    /// ここまでに読んだ付加音への指示。時刻はページの処理を始めてから [0.1 秒]
    pub fn cues(&self) -> &[(u32, Cue)] {
        &self.cues
    }

    /// 処理待ちの途中なら、処理を再開する時刻 [0.1 秒]
    pub fn resumes_at(&self) -> Option<u32> {
        self.waiting.then_some(self.clock)
    }

    fn macro_text(&self, code: u8) -> Arc<[u8]> {
        self.macros.get(&code).cloned().unwrap_or_else(|| default_macro(code).into())
    }
}

/// 読んでいる符号列。マクロ符号はマクロ文に置き換えて読むので、呼び出しの途中の列を積む
struct Input {
    /// (符号列, 次に読む位置)。先頭がデータユニット、末尾が実行中のマクロ文
    frames: Vec<(Arc<[u8]>, usize)>,
    /// 展開したマクロ文の合計 [バイト]
    expanded: usize,
}

impl Input {
    fn next(&mut self) -> Option<u8> {
        loop {
            let (data, pos) = self.frames.last_mut()?;
            if let Some(&b) = data.get(*pos) {
                *pos += 1;
                return Some(b);
            }
            self.frames.pop();
        }
    }

    /// 回数・段数などの 6 ビットのパラメタ (04/0〜07/15)
    fn count(&mut self, default: u8) -> i32 {
        (self.next().unwrap_or(default) & 0x3F) as i32
    }

    /// マクロ文を実行する。最後の符号で呼んだ場合も、呼んだ側の列を積んだまま数えるので、自分を呼ぶマクロは必ず止まる
    fn call(&mut self, text: Arc<[u8]>) {
        let nest = self.frames.len().saturating_sub(1);
        if nest <= MAX_MACRO_NEST && self.expanded + text.len() <= MAX_MACRO_BYTES {
            self.expanded += text.len();
            self.frames.push((text, 0));
        }
    }

    /// 実行中の列で、`a` に続けて `b` のどれかが来る位置までを読み、その前までを返す (なければ終わりまで)。
    /// 見つけた 2 バイトは読んだことにしない
    fn until(&mut self, a: u8, b: &[u8]) -> Vec<u8> {
        let Some((data, pos)) = self.frames.last_mut() else { return Vec::new() };
        let rest = &data[*pos..];
        let n = rest.windows(2).position(|w| w[0] == a && b.contains(&w[1])).unwrap_or(rest.len());
        let out = rest[..n].to_vec();
        *pos += n;
        out
    }
}

/// 縮小着色モード (MCS〜MCT)
struct Tinting {
    /// 開始する直前の表示の機能。終了で戻す
    saved: Attr,
    /// 今の区画で、もう通り過ぎた着色小区画の表示の機能
    done: Vec<Attr>,
}

/// 本文・ヘッダ文のデータユニット 1 つを画面に描く復号器
pub struct Decoder<'a> {
    screen: &'a mut Screen,
    area: Area,
    g: [Set; 4],
    gl: usize,
    gr: usize,
    size: Size,
    attr: Attr,
    reverse: bool,
    /// STL〜SPL の間
    stl: bool,
    /// 囲みの辺
    border: u8,
    write: Write,
    tinting: Option<Tinting>,
    /// 後続の字と合成するノンスペーシングの字
    pending: Vec<Glyph>,
    /// RPC の回数。0 は行末まで
    repeat: Option<i32>,
    /// 動作位置 (表示区画の基準点 = 左下) [1/256]
    x: i32,
    y: i32,
}

impl<'a> Decoder<'a> {
    /// データユニットごとに文字の符号化に関して初期化する (別表第三十号の (3))
    pub fn new(screen: &'a mut Screen, area: Area) -> Self {
        let size = if area == Area::Header { Size::Small } else { Size::Normal };
        let (top, _) = area.span();
        Decoder {
            screen,
            area,
            g: [Set::Kanji, Set::Alnum, Set::Hiragana, Set::Macro],
            gl: 0,
            gr: 2,
            size,
            attr: INITIAL_ATTR,
            reverse: false,
            stl: false,
            border: 0,
            write: Write::Both,
            tinting: None,
            pending: Vec::new(),
            repeat: None,
            x: 0,
            y: top + size.dims().1,
        }
    }

    /// 画面消去と差替コンシールの初期化: コンシール制御を除き、文字の符号化に関して初期化する (別表第三十号の (7)〜(9))
    fn initialize(&mut self) {
        let conceal = self.attr.conceal;
        let fresh = Decoder::new(self.screen, self.area);
        let Decoder { g, gl, gr, size, reverse, stl, border, write, x, y, .. } = fresh;
        (self.g, self.gl, self.gr, self.size, self.x, self.y) = (g, gl, gr, size, x, y);
        (self.reverse, self.stl, self.border, self.write) = (reverse, stl, border, write);
        self.attr = Attr { conceal, ..INITIAL_ATTR };
        self.tinting = None;
        self.pending.clear();
        self.repeat = None;
    }

    fn dims(&self) -> (i32, i32) {
        self.size.dims()
    }

    fn apd(&mut self) {
        let (top, bottom) = self.area.span();
        let h = self.dims().1;
        self.y += h;
        if self.y > bottom {
            self.y = top + h;
        }
    }

    fn apu(&mut self) {
        let (top, bottom) = self.area.span();
        let h = self.dims().1;
        self.y -= h;
        if self.y - h < top {
            self.y = bottom - (bottom - top) % h;
        }
    }

    /// 動作位置前進。行が変わるのは、動いた後の**基準点** (横書は区画の左下、別表第十三号 注2) が表示領域の端を
    /// 越えるときだけ (別表第二十号 別記第10 APF)。区画がはみ出すかどうかは [`Self::draw`] が見る。
    ///
    /// 端とちょうど同じ位置は「越える」とみなさない。縦方向でも、最後の行の基準点は下端とちょうど同じになる
    /// (別表第十三号の図 1) ので、「越える」に等しい場合を含めると最後の行が使えなくなる
    fn apf(&mut self) {
        self.x += self.dims().0;
        if self.x > SCREEN_W {
            self.x = 0;
            self.apd();
        }
    }

    /// APF・PAPF の符号。縮小着色モードでは、動作位置ではなく着色小区画を移動する (別記第11 MCS (1))
    fn advance(&mut self) {
        let (w, h) = self.dims();
        match &mut self.tinting {
            // 移動は現行の表示区画の中だけ ((7))
            Some(t) if t.done.len() < (w / TINT * (h / TINT)) as usize => t.done.push(self.attr),
            Some(_) => {}
            None => self.apf(),
        }
    }

    fn apb(&mut self) {
        let w = self.dims().0;
        self.x -= w;
        if self.x < 0 {
            self.x = (SCREEN_W / w - 1) * w;
            self.apu();
        }
    }

    fn apr(&mut self) {
        self.x = 0;
        self.apd();
    }

    /// 表示区画が表示領域の端を越えるなら、表示の前に改行する (別表第十三号 注7)。
    /// 右端だけでなく、最初の行の縦倍・2 倍の字が上端を越えるときも同じ (TU-TX100 の実機でも改行する)
    fn wrap(&mut self) {
        let (w, h) = self.dims();
        if self.x + w > SCREEN_W || self.y - h < self.area.span().0 {
            self.apr();
        }
    }

    /// スペーシングの字を 1 つ、溜めてあるノンスペーシングの字と合成して表示する (別表第二十号 1(3))。
    /// RPC があれば、合成した後の字を繰り返す (別記第11 RPC)
    fn show(&mut self, glyph: Glyph) {
        let over = std::mem::take(&mut self.pending);
        match self.repeat.take() {
            // 表示領域をはみ出さない範囲で行末まで繰り返し、次の行の最初の位置へ移動する (別記第11 RPC 04/0)
            Some(0) => {
                self.wrap();
                for _ in 0..(SCREEN_W - self.x) / self.dims().0 {
                    self.draw(glyph, &over);
                }
                self.apr();
            }
            n => {
                for _ in 0..n.unwrap_or(1) {
                    self.draw(glyph, &over);
                }
            }
        }
        // 縮小着色モードは続き、次の区画は最初の着色小区画から始まる (別記第11 MCS (6)(7))
        if let Some(t) = &mut self.tinting {
            t.done.clear();
        }
    }

    fn draw(&mut self, glyph: Glyph, over: &[Glyph]) {
        self.wrap();
        let (w, h) = self.dims();
        // 漢字は小形・中形では使えない (別表第十五号)。TU-TX100 は字の場所だけを空ける
        let glyph = match glyph {
            Glyph::Jis(KANJI_FIRST..=KANJI_LAST, _) if matches!(self.size, Size::Small | Size::Medium) => Glyph::Space,
            g => g,
        };
        // 指定していない着色小区画は、その前に指定された表示の機能と同じ (別記第11 MCS (4))
        let mut tint = self.tinting.as_ref().map_or(Vec::new(), |t| t.done.clone());
        if !tint.is_empty() {
            tint.resize((w / TINT * (h / TINT)) as usize, self.attr);
        }
        let mut cell = Cell {
            x: self.x,
            y: self.y - h,
            w,
            h,
            glyph,
            over: over.to_vec(),
            underline: false,
            separated: false,
            border: self.border,
            reverse: self.reverse,
            write: self.write,
            attr: self.attr,
            tint,
        };
        // STL (別記第11): モザイク A・B はそのまま、モザイクを含む合成は合成した後に分離化し、
        // その他はアンダーラインを付ける
        let mosaic = cell.glyphs().any(|g| matches!(g, Glyph::Mosaic(..)));
        cell.separated = self.stl && mosaic;
        cell.underline = self.stl && !mosaic;
        self.screen.put(cell);
        // 表示を行った後は、自動的に動作位置を前進する (別表第十三号 注6)
        self.apf();
    }

    /// 1 バイト (0x21〜0x7E) またはその後続から表示する字形を決める
    fn glyph_in(&mut self, set: Set, b: u8, b2: Option<u8>, gaiji: &drcs::Table) -> Option<Glyph> {
        // 送られていない外字は空白にする
        let mut pattern = |p: Option<&Arc<drcs::Pattern>>| p.map_or(Glyph::Space, |p| self.screen.gaiji_glyph(p));
        Some(match set {
            // 48〜84 区は、DJCS で字形が送られていればそれを使う (別表第二十号 1(4)ウ)。なければ内蔵の字形
            Set::Kanji => match gaiji.djcs(b, b2?) {
                None => Glyph::Jis(b, b2?),
                p => pattern(p),
            },
            Set::Alnum => alnum_jis(b).map_or(Glyph::Space, |(r, c)| Glyph::Jis(r, c)),
            Set::Hiragana | Set::Katakana => {
                let kata = set == Set::Katakana;
                match kana_tail(kata, b) {
                    Some((r, c)) => Glyph::Jis(r, c),
                    None if b <= 0x76 => Glyph::Jis(if kata { 0x25 } else { 0x24 }, b),
                    None => Glyph::Space,
                }
            }
            // 別記第5 の図の空欄は未定義。A・B では何も描かない空白として 1 字分進む。
            // C・D はノンスペーシングなので、符号がなかったのと同じ
            Set::Mosaic(m) if m.is_defined(b) => Glyph::Mosaic(m, b),
            Set::Mosaic(m) if m.non_spacing() => return None,
            Set::Mosaic(_) => Glyph::Space,
            Set::Drcs0 => pattern(gaiji.two_byte(b, b2?)),
            Set::Drcs(n) => pattern(gaiji.one_byte(n, b)),
            Set::Unknown { .. } => Glyph::Space,
            // マクロ符号は run が展開する
            Set::Macro => return None,
        })
    }

    /// データユニットデータ全体を、外字もマクロの定義もない状態で復号する
    pub fn run(self, data: &[u8]) {
        self.run_in(data, &mut Context::default());
    }

    /// データユニットデータ全体を復号する。処理待ちの途中なら何もしない
    pub fn run_in(mut self, data: &[u8], ctx: &mut Context) {
        let mut input = Input { frames: vec![(data.into(), 0)], expanded: 0 };
        let mut single: Option<usize> = None;
        while !ctx.waiting
            && let Some(b) = input.next()
        {
            match b {
                NUL => {}
                APB => self.apb(),
                APF => self.advance(),
                APD => self.apd(),
                APU => self.apu(),
                APR => self.apr(),
                CS => {
                    self.screen.clear(self.area);
                    self.initialize();
                }
                LS0 => self.gl = 0,
                LS1 => self.gl = 1,
                SS2 => single = Some(2),
                SS3 => single = Some(3),
                PAPF => {
                    for _ in 0..input.count(0x40) {
                        self.advance();
                    }
                }
                APS => {
                    // 最初の位置から、指定の回数だけ行前進と前進を行う (別記第10 APS)
                    let r = input.count(0x40);
                    let c = input.count(0x40);
                    self.x = 0;
                    self.y = self.area.span().0 + self.dims().1;
                    for _ in 0..r {
                        self.apd();
                    }
                    for _ in 0..c {
                        self.apf();
                    }
                }
                CAN => {
                    let h = self.dims().1;
                    let width = SCREEN_W - self.x;
                    if width > 0 {
                        self.screen.put(Cell {
                            x: self.x,
                            y: self.y - h,
                            w: width,
                            h,
                            glyph: Glyph::Space,
                            over: Vec::new(),
                            underline: false,
                            separated: false,
                            border: 0,
                            reverse: false,
                            write: Write::Both,
                            attr: Attr { flash: None, conceal: false, ..self.attr },
                            tint: Vec::new(),
                        });
                    }
                }
                ESC => self.escape(&mut input),
                0x01..=0x1F => {}
                // SP は表示区画をすべて背景色に、DEL はすべて前景色にする (別表第二十号 2(3))
                SP => self.show(Glyph::Space),
                DEL => self.show(Glyph::Full),
                0x21..=0x7E | 0xA1..=0xFE => {
                    let idx = single.take().unwrap_or(if b < 0x80 { self.gl } else { self.gr });
                    let set = self.g[idx];
                    let b1 = b & 0x7F;
                    if set == Set::Macro {
                        // マクロ文の符号列をここに置いたように復号する (別表第二十号 1(5)ウ)
                        input.call(ctx.macro_text(b1));
                        continue;
                    }
                    let b2 = if set.two_bytes() { input.next().map(|c| c & 0x7F) } else { None };
                    if let Some(g) = self.glyph_in(set, b1, b2, &ctx.gaiji) {
                        // ノンスペーシングの字は動作位置を進めず、後続の字と合成する (別表第二十号 1(3)、別表第十三号 注6)
                        let hold = match (set, g) {
                            (Set::Kanji, Glyph::Jis(r, c)) => non_spacing_jis(r, c),
                            (Set::Mosaic(m), _) => m.non_spacing(),
                            _ => false,
                        };
                        if hold {
                            self.pending.push(g);
                        } else {
                            self.show(g);
                        }
                    }
                }
                0x80..=0x87 => self.attr.fg = b - BKF,
                SSZ => self.size = Size::Small,
                MSZ => self.size = Size::Medium,
                NSZ => self.size = Size::Normal,
                SZX => {
                    self.size = match input.next() {
                        Some(0x60) => Size::Tiny,
                        Some(0x41) => Size::Tall,
                        Some(0x44) => Size::Wide,
                        Some(0x45) => Size::Double,
                        Some(0x6B) => Size::Special1,
                        Some(0x64) => Size::Special2,
                        _ => self.size,
                    }
                }
                MCS => self.tinting = Some(Tinting { saved: self.attr, done: Vec::new() }),
                MCT => {
                    if let Some(t) = self.tinting.take() {
                        self.attr = t.saved;
                    }
                }
                COL => match input.next() {
                    Some(0x20) => {
                        input.next();
                    }
                    Some(n @ 0x48..=0x4F) => self.attr.fg = n & 15,
                    Some(n @ 0x50..=0x5F) => self.attr.bg = n & 15,
                    _ => {}
                },
                FLC => {
                    self.attr.flash = match input.next() {
                        Some(0x40) => Some(false),
                        Some(0x47) => Some(true),
                        _ => None,
                    }
                }
                CDC => match input.next() {
                    Some(0x40) => self.attr.conceal = ctx.reveal == 0,
                    Some(0x4F) => self.attr.conceal = false,
                    // 差替コンシール。04/0 は単純差替、04/1〜04/10 は第 1〜10 段
                    Some(0x20) => {
                        let stage = input.count(0x40).max(1);
                        if stage <= ctx.reveal as i32 {
                            self.initialize();
                        } else {
                            // コンシール状態では終了までの符号列を無視し、表示の機能も引き継がない
                            input.until(CDC, &[0x4F]);
                        }
                    }
                    _ => {}
                },
                POL => self.reverse = matches!(input.next(), Some(0x41 | 0x42)),
                WMM => {
                    self.write = match input.next() {
                        Some(0x40) => Write::Both,
                        Some(0x44) => Write::Foreground,
                        Some(0x45) => Write::Background,
                        _ => self.write,
                    }
                }
                HLC => {
                    if let Some(n @ 0x40..=0x4F) = input.next() {
                        self.border = n & 15;
                    }
                }
                // 回数の後に文字サイズの変更が入ることがある (別記第6 の第2欄) ので、行末までの個数は表示するときに数える
                RPC => self.repeat = Some(input.count(0x41)),
                STL => self.stl = true,
                SPL => self.stl = false,
                TIME => match input.next() {
                    // 処理待ち: この符号以降の処理を 0.1 秒単位で中断する
                    Some(0x20) => {
                        ctx.clock = ctx.clock.saturating_add(input.count(0x40) as u32);
                        ctx.waiting = ctx.clock > ctx.until;
                    }
                    // 付加音の開始・停止は、鳴らす側が [`Context::cues`] で受け取る
                    Some(0x22) => match input.count(0x40) as u8 {
                        0 => {}
                        n => ctx.cues.push((ctx.clock, Cue::Start(n))),
                    },
                    Some(0x23) => {
                        input.next();
                        ctx.cues.push((ctx.clock, Cue::Stop));
                    }
                    // 02/1 (音ステータス待ち) は未対応
                    Some(0x21..=0x2F) => {
                        input.next();
                    }
                    _ => {}
                },
                MACRO => {
                    // 04/0 定義開始、04/1 定義開始及び実行。04/15 (定義終了) は、定義の終わりとして読めばすることがない
                    if let Some(mode @ (0x40 | 0x41)) = input.next() {
                        // マクロ文の終わりは、定義終了か、次の定義開始 (別記第11 MACRO (1))
                        let def = input.until(MACRO, &[0x40, 0x41, 0x4F]);
                        if let [code @ 0x21..=0x7E, text @ ..] = &def[..] {
                            let text: Arc<[u8]> = text.into();
                            ctx.macros.insert(*code, text.clone());
                            if mode == 0x41 {
                                input.call(text);
                            }
                        }
                    }
                }
                CSI => {
                    while let Some(c) = input.next() {
                        if (0x40..=0x7E).contains(&c) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// ESC で始まる指示・呼出し
    fn escape(&mut self, input: &mut Input) {
        let mut take = || input.next();
        let Some(b) = take() else { return };
        match b {
            0x6E => self.gl = 2,
            0x6F => self.gl = 3,
            0x7E => self.gr = 1,
            0x7D => self.gr = 2,
            0x7C => self.gr = 3,
            0x28..=0x2B => {
                let g = (b - 0x28) as usize;
                let mut f = take().unwrap_or(0);
                let drcs = f == 0x20;
                if drcs {
                    f = take().unwrap_or(0);
                }
                self.g[g] = Set::from_final(f, false, drcs);
            }
            0x24 => {
                let mut f = take().unwrap_or(0);
                let mut g = 0;
                // 2 バイトの DRCS を G0 に指示するときは 02/8 が付く (別表第十九号 注2)
                if (0x28..=0x2B).contains(&f) {
                    g = (f - 0x28) as usize;
                    f = take().unwrap_or(0);
                }
                let drcs = f == 0x20;
                if drcs {
                    f = take().unwrap_or(0);
                }
                self.g[g] = Set::from_final(f, true, drcs);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(src: &str) -> Screen {
        let mut s = Screen::new(false);
        Decoder::new(&mut s, Area::Body).run(&encode(src));
        s
    }

    #[test]
    fn roundtrip_text() {
        let s = decode("文字放送のテスト\nABC 123");
        assert_eq!(s.text(), "文字放送のテスト\nＡＢＣ １２３".replace(' ', ""));
        // 平仮名は GR の 1 バイト、英数は LS1 で GL に呼ぶ
        let e = encode("あA漢");
        assert_eq!(e, vec![0x22 | 0x80, LS1, b'A', LS0, 0x34, 0x41]);
    }

    #[test]
    fn layout_and_wrap() {
        // 標準の大きさで 1 行 15 字。16 字目は次の行の頭
        let s = decode(&"あ".repeat(16));
        let last = s.cells.last().unwrap();
        assert_eq!((last.x, last.y, last.w, last.h), (0, HEADER_H + 24, 16, 24));
        assert_eq!(s.cells[14].x, 14 * 16);
    }

    #[test]
    fn colors_and_sizes() {
        let s = decode("{red}{bg:blue}あ{double}い{dim-cyan}う");
        assert_eq!((s.cells[0].attr.fg, s.cells[0].attr.bg), (1, 4));
        assert_eq!((s.cells[1].w, s.cells[1].h), (32, 48));
        // 最初の行の 2 倍の文字は上端を越えるので、改行してから表示する
        assert_eq!((s.cells[1].x, s.cells[1].y), (0, HEADER_H + 24));
        assert_eq!(s.cells[2].attr.fg, 14);
        assert_eq!(cmla_rgb(12), Some([0, 0, 128]));
        assert_eq!(cmla_rgb(8), None);
    }

    #[test]
    fn katakana_set_and_escape() {
        // G1 に片仮名集合を指示して LS1 で呼ぶ
        let mut s = Screen::new(false);
        Decoder::new(&mut s, Area::Body).run(&[ESC, 0x29, 0x31, LS1, 0x22, 0x79, LS0, 0x30, 0x21]);
        assert_eq!(s.text(), "アー亜");
    }

    /// 符号列をそのまま本文として復号する
    fn body(data: &[&[u8]]) -> Screen {
        let mut s = Screen::new(false);
        Decoder::new(&mut s, Area::Body).run(&data.concat());
        s
    }

    fn pos(s: &Screen) -> Vec<(i32, i32)> {
        s.cells.iter().map(|c| (c.x, c.y - HEADER_H)).collect()
    }

    const A: [u8; 2] = [0x30, 0x21]; // 亜
    const I: [u8; 2] = [0x30, 0x4A]; // 以
    /// G1 にモザイク A〜D を指示して GL に呼び出す (別記第8 の表の終端符号 03/2〜03/5)
    const fn mosaic(f: u8) -> [u8; 4] {
        [ESC, 0x29, f, LS1]
    }

    #[test]
    fn full_line_then_apr_leaves_no_blank_line() {
        // S1。別記第10 APF: 行が変わるのは基準点が端を越えるときだけ。標準 15 字の後の基準点は 240 で、端の 248 を越えない
        let s = body(&[&A.repeat(15), &[APR], &I]);
        assert_eq!(pos(&s)[14..], [(224, 0), (0, 24)]);
        // 小形 31 字の後の基準点は端とちょうど同じ 248。「越える」に当たらない
        let s = body(&[&[SSZ], &A.repeat(31), &[APR], &I]);
        assert_eq!(pos(&s)[30..], [(240, 12), (0, 24)]);
        // APR がなければ、次の字を表示する前に改行する (別表第十三号 注7)
        let s = body(&[&[SSZ], &A.repeat(32)]);
        assert_eq!(pos(&s)[31], (0, 24));
        // 行末に収まらない大きさに変えたときも、改行してから表示する
        let s = body(&[&A.repeat(14), &[SZX, 0x44], &I]);
        assert_eq!((pos(&s)[14], s.cells[14].w), ((0, 24), 32));
        // 残りに収まる中形は、同じ行に続く
        let s = body(&[&A.repeat(15), &[MSZ], &I]);
        assert_eq!(pos(&s)[15], (240, 0));
    }

    #[test]
    fn tall_characters_on_the_first_line_start_on_a_new_line() {
        // Q2。別表第十三号 注7: 上端を越える字は改行してから表示する。TU-TX100 の実機と同じ位置
        // 縦倍・2 倍の 1 行分 (48) 下がり、上に標準の 1 行が空く。次の行は続きから
        let s = body(&[&[SZX, 0x45], &A, &I, &[NSZ, APR], &A]);
        assert_eq!(pos(&s), [(0, 24), (32, 24), (0, 72)]);
        let s = body(&[&[SZX, 0x41], &A]);
        assert_eq!(pos(&s), [(0, 24)]);
        // 2 行目から始めれば上端を越えないので、そのまま入る
        let s = body(&[&[APR, SZX, 0x45], &A]);
        assert_eq!(pos(&s), [(0, 0)]);
    }

    #[test]
    fn kanji_is_blank_in_small_and_medium_sizes() {
        // 別表第十五号: 漢字 (16〜84 区) は小形・中形で使えない。場所だけを空ける (TU-TX100 の実機と同じ)
        for size in [SSZ, MSZ] {
            let s = body(&[&[size], &A, &[0x24, 0x22], &[NSZ], &A]);
            assert_eq!(s.text().replace('\n', ""), "あ亜");
            assert_eq!(s.cells.iter().map(|c| c.x).collect::<Vec<_>>(), [0, 8, 16]);
        }
        // ヘッダ文は初めから小形。英数字・かな・記号は表示する
        let mut s = Screen::new(false);
        Decoder::new(&mut s, Area::Header).run(&encode("RARVS 文字もじカナ★"));
        assert_eq!(s.text(), "ＲＡＲＶＳもじカナ★");
    }

    #[test]
    fn apf_papf_and_aps_wrap_by_the_reference_point() {
        // S1。別記第10 APF・PAPF: 15 回前進しても基準点は 240 で、行は変わらない。中形なら同じ行に入る
        for advance in [&[APF; 15][..], &[PAPF, 0x4F]] {
            assert_eq!(pos(&body(&[advance, &[MSZ], &A])), [(240, 0)]);
            // 標準の字ははみ出すので、次の行の頭 (別表第十三号 注7)
            assert_eq!(pos(&body(&[advance, &A])), [(0, 24)]);
        }
        // 16 回目で 256 となって越えるので、逆の端へ移動して行前進する
        assert_eq!(pos(&body(&[&[PAPF, 0x50, MSZ], &A])), [(0, 24)]);
        // 別記第10 APS: 最初の位置から行前進 2 回と前進 3 回。回数が多ければ APF と同じように行が変わる
        assert_eq!(pos(&body(&[&[APS, 0x42, 0x43], &A])), [(48, 48)]);
        assert_eq!(pos(&body(&[&[APS, 0x42, 0x51], &A])), [(16, 72)]);
    }

    #[test]
    fn rpc_zero_fills_the_line_and_moves_to_the_next() {
        // S2。別記第11 RPC 04/0: はみ出さない範囲で行末まで繰り返し、次の行の最初の位置へ移動する
        let s = body(&[&[RPC, 0x40], &A, &I]);
        assert_eq!(s.cells.len(), 16);
        assert_eq!(pos(&s)[14..], [(224, 0), (0, 24)]);
        // 途中から。小形は端 (248) ちょうどまで入り、空行はできない
        let s = body(&[&A, &[SSZ, RPC, 0x40], &A, &I]);
        assert_eq!(s.cells.len(), 1 + 29 + 1);
        assert_eq!(pos(&s)[29..], [(240, 12), (0, 24)]);
        // 別記第6 の第2欄: 繰り返す字までの間に文字サイズを変えてもよい
        let s = body(&[&[RPC, 0x40, SZX, 0x44], &A]);
        assert_eq!((s.cells.len(), s.cells[6].x), (7, 192));
        // 回数を指定した繰り返しは、最後の字の次から続く
        assert_eq!(pos(&body(&[&[RPC, 0x43], &A, &I]))[2..], [(32, 0), (48, 0)]);
        // 行末に 1 字も入らない位置からは、改行してから行末まで
        let s = body(&[&A.repeat(15), &[RPC, 0x40], &A, &I]);
        assert_eq!((pos(&s)[15], pos(&s)[30]), ((0, 24), (0, 48)));
    }

    #[test]
    fn del_fills_with_the_foreground() {
        // S3。別表第二十号 2(3): SP は区画をすべて背景色、DEL はすべて前景色
        let s = body(&[&[SP, DEL]]);
        assert_eq!((s.cells[0].glyph, s.cells[1].glyph), (Glyph::Space, Glyph::Full));
        assert_eq!(pos(&s), [(0, 0), (16, 0)]);
        assert_eq!(s.text(), "█");
    }

    #[test]
    fn non_spacing_characters_combine_with_the_next() {
        // S4。別表第二十号 1(3): 1 区 13〜18 点と 2 区 94 点。動作位置は進めない (別表第十三号 注6)
        for (r, c) in (0x2D..=0x32).map(|c| (0x21, c)).chain([(0x22, 0x7E)]) {
            let s = body(&[&[r, c], &A, &I]);
            assert_eq!(pos(&s), [(0, 0), (16, 0)]);
            assert_eq!((s.cells[0].glyph, &s.cells[0].over[..]), (Glyph::Jis(0x30, 0x21), &[Glyph::Jis(r, c)][..]));
            assert!(s.cells[1].over.is_empty());
        }
        // 前後の 1 区 12・19 点はスペーシング
        for c in [0x2C, 0x33] {
            assert_eq!(body(&[&[0x21, c], &A]).cells.len(), 2);
        }
        // スペースとも合成する。英数集合の ＾ はスペーシング
        assert_eq!(body(&[&[0x21, 0x30, SP]]).text(), "＾");
        assert_eq!(body(&[&[LS1, 0x5E, b'A']]).cells.len(), 2);
        // 別記第11 RPC: 合成する場合は、合成した後の字を繰り返す
        let s = body(&[&[RPC, 0x43, 0x22, 0x7E], &A]);
        assert!(s.cells.len() == 3 && s.cells.iter().all(|c| c.over == [Glyph::Jis(0x22, 0x7E)]));
    }

    #[test]
    fn non_spacing_mosaics_combine_with_the_next() {
        // S4。別表第二十号 1(3): モザイク C・D (別記第5 (3)(4))。重ねて使える (別記第6 の第1欄)
        let s = body(&[&mosaic(0x34), &[0x21], &mosaic(0x35), &[0x30], &mosaic(0x32), &[0x22], &[SP]]);
        assert_eq!(pos(&s), [(0, 0), (16, 0)]);
        assert_eq!(s.cells[0].glyph, Glyph::Mosaic(MosaicSet::A, 0x22));
        assert_eq!(s.cells[0].over, [Glyph::Mosaic(MosaicSet::C, 0x21), Glyph::Mosaic(MosaicSet::D, 0x30)]);
        assert_eq!(s.cells[1].over, []);
    }

    #[test]
    fn undefined_mosaics_are_blank() {
        // S5。別記第5 の図の空欄。B の 4/0 は 1 字分の空白、D の 2/1 は後続の SP だけになる
        let s = body(&[&mosaic(0x33), &[0x40, 0x21], &mosaic(0x35), &[0x21, SP]]);
        let g: Vec<Glyph> = s.cells.iter().map(|c| c.glyph).collect();
        assert_eq!(g, [Glyph::Space, Glyph::Mosaic(MosaicSet::B, 0x21), Glyph::Space]);
        assert!(s.cells.iter().all(|c| c.over.is_empty()));
    }

    #[test]
    fn stl_underlines_text_and_separates_mosaics() {
        // S6。別記第11 STL: モザイク A・B は合成を行わずに、モザイクを含む合成は合成した後に分離化し、その他はアンダーライン
        let s = body(&[&[STL], &A, &[SP, 0x21, 0x30], &I, &mosaic(0x32), &[0x21], &mosaic(0x34), &[0x21, SP, SPL], &mosaic(0x32), &[0x21, SP]]);
        let f: Vec<(bool, bool)> = s.cells.iter().map(|c| (c.underline, c.separated)).collect();
        let (line, split, none) = ((true, false), (false, true), (false, false));
        assert_eq!(f, [line, line, line, split, split, none, none]);
        // CS は別表第三十号の初期化 (アンダーライン制御は SPL) を行う
        assert!(!body(&[&[STL, CS], &A]).cells[0].underline);
    }

    #[test]
    fn overwriting_hides_only_the_new_cell() {
        // S10。別記第11 WMM 04/0: 書き込むのは新しい字の表示区画だけ。2 倍の字の左下に標準の字を重ねる
        let s = body(&[&[APS, 0x41, 0x40, SZX, 0x45], &A, &[NSZ, APS, 0x41, 0x40], &I]);
        assert_eq!(pos(&s), [(0, 0), (0, 24)]);
        assert_eq!((s.cells[0].w, s.cells[0].h), (32, 48));
        let y = HEADER_H;
        assert_eq!(s.visible(0), [Rect { x: 0, y, w: 32, h: 24 }, Rect { x: 16, y: y + 24, w: 16, h: 24 }]);
        assert_eq!(s.visible(1), [Rect { x: 0, y: y + 24, w: 16, h: 24 }]);
        // 残りもすべて上書きされたら捨てる
        let s = body(&[&[APS, 0x41, 0x40, SZX, 0x45], &A, &[NSZ, APS, 0x40, 0x40], &I, &I, &[APR], &I, &I]);
        assert_eq!(s.cells.len(), 4);
    }

    #[test]
    fn encode_keeps_non_spacing_characters_apart() {
        // 送出側: ノンスペーシングの字は SP と合成して 1 字にする (別表第二十号 1(3))
        let s = decode("＾あ◯い");
        assert_eq!(s.text(), "＾あ◯い");
        assert_eq!(s.cells.len(), 4);
    }

    // ---- S9 マクロ

    #[test]
    fn default_macros_match_the_table() {
        // S9。別表第二十号 別記第8 の表 (終端符号は注 1 の F1〜F24 を別表第十九号 注2 の値にしたもの)
        for (code, want) in [
            (0x60, "1b24421b294a1b2a301b2b20700f1b7d"),
            (0x61, "1b24421b29311b2a301b2b20700f1b7d"),
            (0x62, "1b24421b2920411b2a301b2b20700f1b7d"),
            (0x63, "1b28321b29341b2a351b2b20700f1b7d"),
            (0x64, "1b28321b29331b2a351b2b20700f1b7d"),
            (0x65, "1b28321b2920411b2a351b2b20700f1b7d"),
            (0x66, "1b2820411b2920421b2a20431b2b20700f1b7d"),
            (0x67, "1b2820441b2920451b2a20461b2b20700f1b7d"),
            (0x68, "1b2820471b2920481b2a20491b2b20700f1b7d"),
            (0x69, "1b28204a1b29204b1b2a204c1b2b20700f1b7d"),
            (0x6A, "1b28204d1b29204e1b2a204f1b2b20700f1b7d"),
            (0x6B, "1b24421b2920421b2a301b2b20700f1b7d"),
            (0x6C, "1b24421b2920431b2a301b2b20700f1b7d"),
            (0x6D, "1b24421b2920441b2a301b2b20700f1b7d"),
            (0x6E, "1b28311b29301b2a4a1b2b20700f1b7d"),
            (0x6F, "1b284a1b29321b2a20411b2b20700f1b7d"),
        ] {
            let got: String = default_macro(code).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(got, want, "{code:02x}");
        }
        // 注 2: 2/1〜5/15 と 7/0〜7/14 は空白
        assert!((0x21..=0x5F).chain(0x70..=0x7E).all(|c| default_macro(c).is_empty()));
    }

    #[test]
    fn default_macro_changes_the_designation() {
        // S9。別表第二十号 1(5)ウ、別記第8: G3 の初期状態はマクロ (別表第三十号 6) なので、SS3 6/1 で G1 が片仮名になる
        let s = body(&[&[SS3, 0x61, LS1, 0x22, LS0], &A]);
        assert_eq!(s.text(), "ア亜");
        // 6/14 で G2 (GR) は英数になり、G3 はマクロのまま (02/11 02/0 07/0) なので、6/0 で元に戻せる
        let s = body(&[&[SS3, 0x6E, 0xC1, SS3, 0x60, 0xA2], &A]);
        assert_eq!(s.text(), "Ａあ亜");
        // 空白のマクロは何もしない
        assert_eq!(body(&[&[SS3, 0x21], &A]).text(), "亜");
    }

    #[test]
    fn macro_definition_and_execution() {
        // S9。別記第11 MACRO (1): 定義開始、マクロ文番号、マクロ文、定義終了。定義だけでは表示しない
        let s = body(&[&[MACRO, 0x40, 0x21, BKF + 1], &A, &[MACRO, 0x4F], &I, &[SS3, 0x21], &I]);
        assert_eq!(s.text(), "以亜以");
        // マクロ文の制御符号は、呼んだ後の符号にも効く
        assert_eq!(s.cells.iter().map(|c| c.attr.fg).collect::<Vec<_>>(), [7, 1, 1]);
        // (2) 04/1: 定義して 1 回実行する。(1) 次の定義開始もマクロ文の終わりになる
        let s = body(&[&[MACRO, 0x41, 0x21], &A, &[MACRO, 0x40, 0x22], &I, &[MACRO, 0x4F, SS3, 0x22, SS3, 0x21]]);
        assert_eq!(s.text(), "亜以亜");
        // デフォルトマクロ文も定義し直せる
        assert_eq!(body(&[&[MACRO, 0x40, 0x61], &A, &[MACRO, 0x4F, SS3, 0x61]]).text(), "亜");
        // 別記第6 注2: 展開した符号列として扱うので、パラメタがマクロ文の外に続いてもよい
        let s = body(&[&[MACRO, 0x40, 0x21, COL, MACRO, 0x4F, SS3, 0x21, 0x49], &A]);
        assert_eq!((s.cells.len(), s.cells[0].attr.fg), (1, 9));
        // 定義終了がなければデータユニットの終わりまで (別表第三十号 8: マクロ指定の初期状態は 04/15)
        assert!(body(&[&[MACRO, 0x40, 0x21], &A]).cells.is_empty());
    }

    #[test]
    fn macros_last_through_the_page() {
        // S9。別表第三十号: マクロ文定義を初期化するのはデータヘッダで、データユニットと画面消去 (注 (8)) ではしない
        let mut s = Screen::new(false);
        let mut ctx = Context::default();
        Decoder::new(&mut s, Area::Header).run_in(&[&[MACRO, 0x40, 0x21][..], &A, &[MACRO, 0x4F]].concat(), &mut ctx);
        Decoder::new(&mut s, Area::Body).run_in(&[CS, SS3, 0x21], &mut ctx);
        assert_eq!(s.text(), "亜");
    }

    #[test]
    fn macro_nesting_stops() {
        // S9。別記第11 MACRO: 入れ子は 8 まで。マクロ k は「以」を書いてからマクロ k + 1 を呼ぶ
        let chain: Vec<u8> = (0x21..0x35).flat_map(|k| [&[MACRO, 0x40, k][..], &I, &[SS3, k + 1]].concat()).collect();
        let s = body(&[&chain, &[MACRO, 0x4F, SS3, 0x21], &A]);
        assert_eq!(s.text(), "以以以以以以以以以亜");
        // 自分を呼ぶマクロ。最後の符号で呼んでも止まり、呼んだ側の続きへ戻る
        let s = body(&[&[MACRO, 0x40, 0x21], &I, &[SS3, 0x21, MACRO, 0x4F, SS3, 0x21], &A]);
        assert_eq!(s.text(), "以以以以以以以以以亜");
        // 自分を何度も呼ぶと入れ子 8 段でも 20 の 9 乗回になる。展開の合計で止める
        let s = body(&[&[MACRO, 0x40, 0x21], &[SS3, 0x21].repeat(20), &[MACRO, 0x4F, SS3, 0x21], &A]);
        assert_eq!(s.text(), "亜");
    }

    // ---- S9 DRCS

    #[test]
    fn drcs_characters_are_displayed() {
        // S9。別表第十九号 注2: DRCS-1 は ESC 02/9 02/0 04/1、DRCS-0 は ESC 02/4 02/8 02/0 04/0 (G0)
        let mut ctx = Context::default();
        let glyph = |k: u8| [k; 48];
        ctx.gaiji.load(drcs::UNIT_DRCS1, &[&[0, 0x73, 0x41, 0x21][..], &glyph(1), &glyph(2)].concat());
        ctx.gaiji.load(drcs::UNIT_DRCS2, &[&[0, 0x73, 0x30, 0x21][..], &glyph(3)].concat());
        let mut run = |data: &[u8]| {
            let mut s = Screen::new(false);
            Decoder::new(&mut s, Area::Body).run_in(data, &mut ctx);
            s
        };
        let s = run(&[ESC, 0x29, 0x20, 0x41, LS1, 0x21, 0x22, 0x21, 0x23, ESC, 0x24, 0x28, 0x20, 0x40, LS0, 0x30, 0x21]);
        let g: Vec<Glyph> = s.cells.iter().map(|c| c.glyph).collect();
        // 送られていない 2/3 は空白。同じ字は字形を共有する
        assert_eq!(g, [Glyph::Gaiji(0), Glyph::Gaiji(1), Glyph::Gaiji(0), Glyph::Space, Glyph::Gaiji(2)]);
        assert_eq!(pos(&s)[4], (64, 0));
        assert_eq!(s.gaiji.len(), 3);
        // デフォルトマクロ 6/2 でも G1 が DRCS-1 になる (別記第8)
        assert_eq!(run(&[SS3, 0x62, LS1, 0x21]).cells[0].glyph, Glyph::Gaiji(0));
        // DJCS は漢字系集合の 48 区 1 点から (別表第二十号 1(4)ウ)。送られていない字は内蔵の字形
        ctx.gaiji.load(drcs::UNIT_DJCS, &[&[0, 0x6B, 0x50, 0x21][..], &[0xFF; 40]].concat());
        let mut s = Screen::new(false);
        Decoder::new(&mut s, Area::Body).run_in(&[0x50, 0x21, 0x50, 0x22], &mut ctx);
        assert_eq!((s.cells[0].glyph, s.cells[1].glyph), (Glyph::Gaiji(0), Glyph::Jis(0x50, 0x22)));
    }

    // ---- S7 縮小着色

    /// 区画の着色小区画ごとの前景色 (段ごと)
    fn tints(c: &Cell) -> Vec<Vec<u8>> {
        let (cols, rows) = (c.w / 4, c.h / 4);
        let at = |x: i32, y: i32| c.paint(true, (x as f32 + 0.5) / cols as f32, (y as f32 + 0.5) / rows as f32, false).unwrap();
        (0..rows).map(|y| (0..cols).map(|x| at(x, y)).collect()).collect()
    }

    const RED: u8 = BKF + 1;
    const GREEN: u8 = BKF + 2;

    #[test]
    fn small_area_colouring_runs_row_by_row() {
        // S7。別記第11 MCS (1)ア の図: 標準は横 4 × 縦 6 の着色小区画で、左上から右へ、次に下の段へ進む。
        // 6 番目 (2 段目の 2 つ目) から赤、19 番目 (5 段目の 3 つ目) から緑。(4) 指定のない小区画は前の指定と同じ
        let s = body(&[&[MCS, PAPF, 0x45, RED, PAPF, 0x4D, GREEN], &A, &[MCT], &I]);
        let t = tints(&s.cells[0]);
        assert_eq!(t, [[7, 7, 7, 7], [7, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 1], [1, 1, 2, 2], [2, 2, 2, 2]]);
        // (1) 間の PAPF は小区画の移動で、動作位置は進まない。MCT で開始の直前の表示の機能に戻る
        assert_eq!(pos(&s), [(0, 0), (16, 0)]);
        assert_eq!(tints(&s.cells[1]), vec![vec![7; 4]; 6]);
        // APF でも同じ。小形は横 2 × 縦 3
        let s = body(&[&[SSZ, MCS, APF, APF, APF, RED], &A, &[MCT]]);
        assert_eq!(tints(&s.cells[0]), [[7, 7], [7, 1], [1, 1]]);
    }

    #[test]
    fn small_area_colouring_continues_to_the_next_character() {
        // S7。別記第11 MCS (4)(6): 縮小着色モードは続き、次の字で指定がなければ最後の指定と同じ
        let s = body(&[&[MCS, RED, APF, GREEN], &A, &I, &[APF, RED], &A, &[MCT]]);
        assert_eq!(tints(&s.cells[0])[0], [1, 2, 2, 2]);
        assert_eq!(tints(&s.cells[1]), vec![vec![2; 4]; 6]);
        assert_eq!((&tints(&s.cells[2])[0][..], pos(&s)[2]), (&[2, 1, 1, 1][..], (32, 0)));
        // (2) 背景色・フラッシング・単純コンシールも指定できる
        let s = body(&[&[MCS, COL, 0x54, APF, FLC, 0x40, APF, CDC, 0x40], &A, &[MCT, SP]]);
        let c = &s.cells[0];
        let at = |x: f32, dark: bool| c.paint(true, x, 0.05, dark);
        assert_eq!((at(0.1, true), at(0.4, false), at(0.4, true), at(0.6, false)), (Some(7), Some(7), Some(4), Some(4)));
        assert_eq!(s.cells[1].attr, INITIAL_ATTR);
        // 別記第6 の第2欄: RPC で繰り返す字に使える。(7) 区画の外への移動は無視する
        let s = body(&[&[RPC, 0x42, MCS, RED, APF, GREEN, PAPF, 0x7F, RED], &A, &[MCT]]);
        assert!(s.cells.len() == 2 && s.cells.iter().all(|c| tints(c)[5] == [2; 4] && tints(c)[0] == [1, 2, 2, 2]));
        // (5) 開始時の表示の機能は、開始の前に指定したもの
        assert_eq!(tints(&body(&[&[RED, MCS, APF, GREEN], &A]).cells[0])[0], [1, 2, 2, 2]);
    }

    // ---- S8

    #[test]
    fn borders() {
        // S8。別記第11 HLC: 04/n の b1〜b4 が辺を選び、04/0 で終わる
        let s = body(&[&[HLC, 0x4D], &A, &[HLC, 0x46], &A, &[HLC, 0x40], &A]);
        let b: Vec<u8> = s.cells.iter().map(|c| c.border).collect();
        assert_eq!(b, [BORDER_LEFT | BORDER_TOP | BORDER_BOTTOM, BORDER_TOP | BORDER_RIGHT, 0]);
        // CS は囲み・書込みモード・縮小着色も初期化する (別表第三十号 注 (8))
        let s = body(&[&[HLC, 0x4F, WMM, 0x44, POL, 0x41, MCS, RED, APF, CS], &A]);
        let c = &s.cells[0];
        assert_eq!((c.border, c.write, c.reverse, c.attr, &c.tint[..]), (0, Write::Both, false, INITIAL_ATTR, &[][..]));
    }

    #[test]
    fn simple_conceal() {
        // S8。別記第11 CDC (1): 全表示区画を背景色とし、間の表示の機能は引き継ぐ
        let data = [&[CDC, 0x40, COL, 0x54, RED][..], &A, &[CDC, 0x4F], &I].concat();
        let s = body(&[&data]);
        assert_eq!(pos(&s), [(0, 0), (16, 0)]);
        assert_eq!((s.cells[0].paint(true, 0.5, 0.5, false), s.cells[1].paint(true, 0.5, 0.5, false)), (Some(4), Some(1)));
        assert_eq!(s.text(), "以");
        assert_eq!(decode("問{conceal}答{/conceal}終").text(), "問終");
        // 反転極性でも背景色 (別表第十六号: 極性反転が先)
        assert_eq!(body(&[&[CDC, 0x40, POL, 0x41, SP]]).cells[0].paint(false, 0.5, 0.5, false), Some(TRANSPARENT));
        // コンシール状態を解除する
        let mut s = Screen::new(false);
        let mut ctx = Context { reveal: 1, ..Context::default() };
        Decoder::new(&mut s, Area::Body).run_in(&data, &mut ctx);
        assert_eq!(s.text(), "亜以");
        // 別表第三十号 注 (8): CS はコンシール制御を初期化しない
        assert!(body(&[&[CDC, 0x40, CS], &A]).cells[0].attr.conceal);
    }

    #[test]
    fn replacement_conceal() {
        // S8。別記第11 CDC (2): コンシール状態では開始から終了までを無視し、表示の機能も引き継がない。段を選ぶとそこまで表示する
        let data = [
            &I[..],
            &[CDC, 0x20, 0x41, RED],
            &A,
            &[CDC, 0x4F, CDC, 0x20, 0x42, APS, 0x41, 0x40],
            &A,
            &[CDC, 0x4F],
        ]
        .concat();
        let run = |reveal: u8, data: &[u8]| {
            let mut s = Screen::new(false);
            let mut ctx = Context { reveal, ..Context::default() };
            Decoder::new(&mut s, Area::Body).run_in(data, &mut ctx);
            s
        };
        assert_eq!(run(0, &data).text(), "以");
        let s = run(0, &[&data[..], &A].concat());
        assert_eq!((pos(&s)[1], s.cells[1].attr.fg), ((16, 0), 7));
        // 別表第三十号: 差替コンシールは動作位置も初期化するので、第 1 段は最初の位置から書き替える
        assert_eq!(run(1, &data).text(), "亜");
        assert_eq!(run(1, &data).cells[0].attr.fg, 1);
        let s = run(2, &data);
        assert_eq!((s.text(), s.cells[1].attr.fg), ("亜\n亜".into(), 7));
        // 単純差替 (04/0) は 1 で表示する
        assert_eq!(run(0, &[CDC, 0x20, 0x40, DEL, CDC, 0x4F]).cells.len(), 0);
        assert_eq!(run(1, &[CDC, 0x20, 0x40, DEL, CDC, 0x4F]).cells.len(), 1);
    }

    #[test]
    fn write_modes() {
        // S8。別記第11 WMM: 04/4 は前景色の部分だけ、04/5 は背景色の部分だけを書き込む
        let paint = |c: &Cell, on: bool| c.paint(on, 0.5, 0.5, false);
        let s = body(&[&[COL, 0x54], &A, &[APB, WMM, 0x44], &I, &[APB, WMM, 0x45, POL, 0x41], &I, &[WMM, 0x40]]);
        let [a, fore, back] = &s.cells[..] else { panic!("{}", s.cells.len()) };
        assert_eq!((paint(fore, true), paint(fore, false)), (Some(7), None));
        // 反転極性 (別表第十六号で先) の後の背景だけを書き込む
        assert_eq!((paint(back, true), paint(back, false)), (Some(4), None));
        assert_eq!(a.write, Write::Both);
        // 重ねた区画の下も描く必要がある
        assert_eq!(s.visible(0), [a.rect()]);
        // 04/0 に戻した後の字は、下をすべて隠す
        let s = body(&[&A, &[APB, WMM, 0x44], &I, &[APB, WMM, 0x40], &I]);
        assert_eq!(s.cells.len(), 1);
    }

    #[test]
    fn wait_splits_the_display_into_stages() {
        // S8。別記第11 TIME 02/0: この符号以降の処理を 0.1 秒 × N2 だけ中断する。続くデータユニットも待つ
        let units = [[&A[..], &[TIME, 0x20, 0x45], &I, &[TIME, 0x20, 0x7F, CS], &A].concat(), DEL_ONLY.to_vec()];
        const DEL_ONLY: &[u8] = &[APS, 0x41, 0x40, DEL];
        let at = |t: u32| {
            let mut s = Screen::new(false);
            let mut ctx = Context::at(t);
            for u in &units {
                Decoder::new(&mut s, Area::Body).run_in(u, &mut ctx);
            }
            (s.text(), ctx.resumes_at())
        };
        assert_eq!(at(0), ("亜".into(), Some(5)));
        assert_eq!(at(4), ("亜".into(), Some(5)));
        assert_eq!(at(5), ("亜以".into(), Some(68)));
        assert_eq!(at(68), ("亜\n█".into(), None));
        assert_eq!(at(u32::MAX), at(68));
        // 02/1〜02/3 (付加音) はパラメタを読み飛ばす
        assert_eq!(body(&[&[TIME, 0x21, 0x41, TIME, 0x22, 0x41, TIME, 0x23, 0x40], &A]).text(), "亜");
    }
}
