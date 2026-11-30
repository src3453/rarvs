//! MPEG-2 (ISO/IEC 13818-2) の I/P/B フレーム符号化と復号。
//! 動き補償はフレーム予測とフィールド予測 (インターレース) の両方に対応する。
//!
//! Main Profile @ Main Level、4:2:0 のエレメンタリストリームを組み立て、同じものを復号する。
//! 画質に効く仕組み (DCT・量子化マトリクス・レート制御・動き補償・スライス) は
//! ビットストリームの構文にそのまま載る。

pub mod bits;
pub mod decode;
pub mod encode;
pub mod tables;
pub mod vlc;

pub use decode::{DecodeStats, DecodedFrame, Decoder};
pub use encode::{EncodedFrame, Encoder, MotionVector};

/// 符号化の制御パラメータ。コンテナ (DVD / VCD など) の仕様値をここへ落とす。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EncodeParams {
    /// 映像の目標ビットレート [kbps]
    pub bitrate_kbps: f32,
    /// GOP 長 [フレーム] (I フレームの間隔)
    pub gop_frames: u32,
    /// P フレームの動き探索範囲 [画素]
    pub motion_search: u32,
    /// アンカーフレーム間に挟む B フレームの枚数 (0 = I/P のみ)
    pub b_frames: u32,
    /// フィールド動き補償 (インターレースのフィールド単位の動き)
    pub field_motion: bool,
    /// レート制御の追従 (0 = 遅い、1 = 速い)
    pub rate_control: f32,
    /// 固定 Q モード。Some(q) なら目標ビットレートの代わりに Q を直接使う (1..=31)
    pub fixed_q: Option<u32>,
}

impl Default for EncodeParams {
    fn default() -> Self {
        Self {
            bitrate_kbps: 6000.0,
            gop_frames: 15,
            motion_search: 12,
            b_frames: 0,
            field_motion: false,
            rate_control: 0.5,
            fixed_q: None,
        }
    }
}

/// ピクチャの種類。B は前後のアンカー (I/P) を参照する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureKind {
    I,
    P,
    B,
}

/// マクロブロックの動き補償モード (全画素精度)。
///
/// フィールドモードの `dy` はフィールドライン単位 (フレームラインの 2 倍の細かさ)。
/// `select` は参照フィールド (0 = トップ、1 = ボトム)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PredMode {
    Frame {
        dx: i32,
        dy: i32,
    },
    Field {
        dx: [i32; 2],
        dy: [i32; 2],
        select: [u8; 2],
    },
}

impl PredMode {
    pub(crate) fn is_field(self) -> bool {
        matches!(self, PredMode::Field { .. })
    }

    pub(crate) fn is_zero_frame(self) -> bool {
        matches!(self, PredMode::Frame { dx: 0, dy: 0 })
    }
}

/// マクロブロック 1 個 (6 ブロック) の予測画素。フィールドモードでは
/// ブロックの各行を対応するフィールドのラインから取る (MPEG-2 のフィールド MC)。
pub(crate) fn pred_mb(reference: &Yuv420, mode: PredMode, mx: usize, my: usize) -> [[f32; 64]; 6] {
    let (x0, y0) = (mx * 16, my * 16);
    let mut out = [[0f32; 64]; 6];
    for bi in 0..6 {
        let (plane, pw, ph, sx, sy) = match bi {
            0 => (&reference.y, reference.width, reference.height, x0, y0),
            1 => (&reference.y, reference.width, reference.height, x0 + 8, y0),
            2 => (&reference.y, reference.width, reference.height, x0, y0 + 8),
            3 => (
                &reference.y,
                reference.width,
                reference.height,
                x0 + 8,
                y0 + 8,
            ),
            4 => (
                &reference.cb,
                reference.cw(),
                reference.ch(),
                mx * 8,
                my * 8,
            ),
            _ => (
                &reference.cr,
                reference.cw(),
                reference.ch(),
                mx * 8,
                my * 8,
            ),
        };
        for v in 0..8 {
            for u in 0..8 {
                out[bi][v * 8 + u] = match mode {
                    PredMode::Frame { dx, dy } => {
                        let (dx, dy) = if bi < 4 { (dx, dy) } else { (dx / 2, dy / 2) };
                        let x = (sx as i32 + u as i32 + dx).clamp(0, pw as i32 - 1) as usize;
                        let y = (sy as i32 + v as i32 + dy).clamp(0, ph as i32 - 1) as usize;
                        plane[y * pw + x] as f32
                    }
                    PredMode::Field { dx, dy, select } => {
                        let f = (sy + v) & 1;
                        let (dx, dy) = if bi < 4 {
                            (dx[f], dy[f])
                        } else {
                            (dx[f] / 2, dy[f] / 2)
                        };
                        let line = (((sy + v) / 2) as i32 + dy).clamp(0, (ph / 2) as i32 - 1);
                        let ry = (2 * line as usize + select[f] as usize).min(ph - 1);
                        let x = (sx as i32 + u as i32 + dx).clamp(0, pw as i32 - 1) as usize;
                        plane[ry * pw + x] as f32
                    }
                };
            }
        }
    }
    out
}

/// B ピクチャの双方向予測。MPEG-2 と同じ `(a + b + 1) >> 1` で丸める。
pub(crate) fn average_pred(a: &[f32; 64], b: &[f32; 64]) -> [f32; 64] {
    let mut out = [0f32; 64];
    for i in 0..64 {
        out[i] = ((a[i] as u16 + b[i] as u16 + 1) >> 1) as f32;
    }
    out
}

/// 符号化する映像のタイミング。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodecFormat {
    pub width: usize,
    pub height: usize,
    /// フレーム周波数 (29.97 / 25)。ヘッダの frame_rate_code に使う
    pub frame_rate: u32,
    pub frame_rate_num: u32,
    pub frame_rate_den: u32,
    pub pal: bool,
    /// 表示の縦横比 (横, 縦)。sequence header の aspect_ratio_information に書く
    pub aspect: (u32, u32),
}

impl CodecFormat {
    pub const fn mb_width(self) -> usize {
        self.width / 16
    }

    pub const fn mb_height(self) -> usize {
        self.height / 16
    }

    pub const fn frame_rate_code(self) -> u8 {
        if self.pal { 3 } else { 4 }
    }
}

/// 4:2:0 の 8 bit 映像平面 (Y は全解像度、Cb/Cr は縦横 1/2)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yuv420 {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u8>,
    pub cb: Vec<u8>,
    pub cr: Vec<u8>,
}

impl Yuv420 {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            y: vec![128; width * height],
            cb: vec![128; (width / 2) * (height / 2)],
            cr: vec![128; (width / 2) * (height / 2)],
        }
    }

    pub fn cw(&self) -> usize {
        self.width / 2
    }

    pub fn ch(&self) -> usize {
        self.height / 2
    }

    #[inline]
    pub fn y_at(&self, x: usize, y: usize) -> u8 {
        self.y[y * self.width + x]
    }

    #[inline]
    pub fn c_at(&self, plane: bool, x: usize, y: usize) -> u8 {
        let cw = self.cw();
        let p = if plane { &self.cr } else { &self.cb };
        p[y * cw + x]
    }

    pub fn copy_mb_from(&mut self, src: &Yuv420, mx: usize, my: usize) {
        let (x, y) = (mx * 16, my * 16);
        for row in 0..16 {
            let d = (y + row) * self.width + x;
            self.y[d..d + 16].copy_from_slice(&src.y[d..d + 16]);
        }
        let (cx, cy) = (mx * 8, my * 8);
        let cw = self.cw();
        for row in 0..8 {
            let d = (cy + row) * cw + cx;
            self.cb[d..d + 8].copy_from_slice(&src.cb[d..d + 8]);
            self.cr[d..d + 8].copy_from_slice(&src.cr[d..d + 8]);
        }
    }
}

/// MPEG-2 の標準量子化マトリクス (イントラ、ラスタ順)。
pub const INTRA_MATRIX: [u8; 64] = [
    8, 16, 19, 22, 26, 27, 29, 34, 16, 16, 22, 24, 27, 29, 34, 37, 19, 22, 26, 27, 29, 34, 34, 38,
    22, 22, 26, 27, 29, 34, 37, 40, 22, 26, 27, 29, 32, 35, 40, 48, 26, 27, 29, 32, 35, 40, 48, 58,
    26, 27, 29, 34, 38, 46, 56, 69, 27, 29, 35, 38, 46, 56, 69, 83,
];

/// 非イントラの標準量子化マトリクス (すべて 16)。
pub const NON_INTRA_MATRIX: [u8; 64] = [16; 64];
