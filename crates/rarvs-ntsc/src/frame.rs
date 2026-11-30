//! 画像バッファとコンポジット信号のフィールドバッファ。
//!
//! [`Field`] は `rarvs-core` が所有する (RF・TBC などの効果クレートが共有するため)。

pub use rarvs_core::field::Field;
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
