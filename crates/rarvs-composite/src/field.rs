//! 1 フィールド分のコンポジット信号バッファ。
//!
//! 信号形式に依存しない参照 (`Standard`) だけを持ち、RF・TBC・受像機などの効果クレートが共有する。

use crate::timing::{NTSC, Standard};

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
    /// 色の搬送波が映像と一緒にずれているラインごとの量 [サンプル] (空なら 0)。
    ///
    /// 低域変換のテープでは、時間軸が揺れても再生した副搬送波の位相は動かない (デッキの APC が保つ)。
    /// ここの信号では Y と C をまとめてずらすので、C の位相も 1 サンプルあたり 90° 回ってしまう。
    /// その量をここに持ち、受像機は副搬送波の同期で差し引く。時間軸を直す装置 (TBC) は直したぶんを引いておく。
    /// 搬送波が本当に時間軸と一緒に動く信号 (放送、コンポジットを直接 FM 記録する Type C・レーザーディスク) では空のまま
    pub chroma_skew: Vec<f32>,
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
            chroma_skew: Vec::new(),
            parity: 0,
            frame: 0,
            index: 0,
        }
    }

    /// 新しいフィールドを始める
    pub fn set_index(&mut self, index: u64) {
        self.chroma_skew.clear();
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
