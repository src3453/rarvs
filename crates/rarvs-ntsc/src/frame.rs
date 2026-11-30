//! 画像バッファとコンポジット信号のフィールドバッファ。

use crate::timing::{NTSC, Standard};

pub use rarvs_core::video::{LinearFrame, RgbFrame, RgbaFrame, VideoFrame, sanitize};

/// コンポジットエンコーダへ直接渡す YIQ テスト信号。Y/I/Q は白レベルを 1 とする。
#[derive(Clone, Debug)]
pub struct YiqFrame {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[f32; 3]>,
}

impl YiqFrame {
    pub fn new(width: usize, height: usize, color: [f32; 3]) -> Self {
        Self { width, height, data: vec![color; width * height] }
    }
}

/// 1 フィールド分の映像信号 (raster_lines × line_samples, 単位 IRE)。
///
/// 有効映像だけでなく、等化パルス・垂直同期・VBI を含む全ラスタを持つ ([`crate::raster`])。
/// バッファの先頭は垂直同期の始まるライン、有効映像の 1 行目は [`Field::active_index`] で求める。
///
/// 通常はコンポジット信号 (`data`)。S 映像 (Y/C 分離) で送るときは `separate` が立ち、
/// `data` が Y (同期付き)、`chroma` が C (バースト付き) になる。
/// コンポーネントで送るときは `component` も立ち、`chroma` が Pb、`chroma_r` が Pr (どちらもベースバンド、
/// 単位は IRE で ±span/2 が色差の最大振幅) になる。
#[derive(Clone, Debug)]
pub struct Field {
    /// この信号のテレビ方式
    pub std: &'static Standard,
    pub data: Vec<f32>,
    /// S 映像のとき true (`data` = Y, `chroma` = C)
    pub separate: bool,
    /// S 映像の C 信号 (`separate` のときだけ使う)。コンポーネントなら Pb
    pub chroma: Vec<f32>,
    /// コンポーネント (Y, Pb, Pr) のとき true (`separate` も立つ)
    pub component: bool,
    /// コンポーネントの Pr (`component` のときだけ使う)
    pub chroma_r: Vec<f32>,
    /// 0 = 第 1 (偶数ライン) フィールド, 1 = 第 2 (奇数ライン) フィールド
    pub parity: u8,
    /// フレーム番号
    pub frame: u64,
    /// 通算フィールド番号
    pub index: u64,
}

impl Default for Field {
    fn default() -> Self {
        Self::new(&NTSC)
    }
}

impl Field {
    pub fn new(std: &'static Standard) -> Self {
        Self {
            std,
            data: vec![0.0; std.raster_lines * std.line_samples],
            separate: false,
            chroma: Vec::new(),
            component: false,
            chroma_r: Vec::new(),
            parity: 0,
            frame: 0,
            index: 0,
        }
    }

    pub fn set_index(&mut self, index: u64) {
        self.index = index;
        self.parity = (index & 1) as u8;
        self.frame = index / 2;
    }

    /// バッファのライン数 (帰線区間込み)
    #[inline]
    pub fn lines(&self) -> usize {
        self.std.raster_lines
    }

    /// 有効映像の l 行目 (フレーム画像の行 2l + parity) がバッファの何ライン目か
    #[inline]
    pub fn active_index(&self, l: usize) -> usize {
        self.std.active_raster_index(self.parity) + l
    }

    /// バッファの l ライン目の通算ライン番号
    #[inline]
    pub fn stream_line(&self, l: usize) -> u64 {
        self.std.stream_line(l, self.frame, self.parity)
    }

    /// バッファの l ライン目 (帰線区間込み)
    pub fn line(&self, l: usize) -> &[f32] {
        &self.data[l * self.std.line_samples..(l + 1) * self.std.line_samples]
    }

    pub fn line_mut(&mut self, l: usize) -> &mut [f32] {
        &mut self.data[l * self.std.line_samples..(l + 1) * self.std.line_samples]
    }

    /// S 映像に切り替え、C 信号の領域を用意する
    pub fn set_separate(&mut self, separate: bool) {
        self.separate = separate;
        self.component = false;
        if separate && self.chroma.len() != self.data.len() {
            self.chroma = vec![0.0; self.data.len()];
        }
    }

    /// コンポーネント (Y, Pb, Pr) に切り替え、色差の領域を用意する
    pub fn set_component(&mut self) {
        self.set_separate(true);
        self.component = true;
        if self.chroma_r.len() != self.data.len() {
            self.chroma_r = vec![0.0; self.data.len()];
        }
    }

    /// S 映像の C 信号のライン (コンポジット・コンポーネントなら None)
    pub fn chroma_line(&self, l: usize) -> Option<&[f32]> {
        let ls = self.std.line_samples;
        (self.separate && !self.component).then(|| &self.chroma[l * ls..(l + 1) * ls])
    }

    /// コンポーネントの (Pb, Pr) のライン (コンポーネントでなければ None)
    pub fn component_lines(&self, l: usize) -> Option<(&[f32], &[f32])> {
        let ls = self.std.line_samples;
        self.component.then(|| (&self.chroma[l * ls..(l + 1) * ls], &self.chroma_r[l * ls..(l + 1) * ls]))
    }

    /// Y (またはコンポジット) と C (S 映像のときだけ) のラインを同時に借りる
    pub fn lines_mut(&mut self, l: usize) -> (&mut [f32], Option<&mut [f32]>) {
        let ls = self.std.line_samples;
        let y = &mut self.data[l * ls..(l + 1) * ls];
        let c = if self.separate && !self.component { Some(&mut self.chroma[l * ls..(l + 1) * ls]) } else { None };
        (y, c)
    }
}
