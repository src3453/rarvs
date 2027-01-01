//! 入出力の映像の形式。Web 版 (`crates/rarvs-web`) もこのファイルを使う。

use rarvs_ntsc::Standard;

/// 音声処理のサンプリング周波数
pub const AUDIO_RATE: u32 = 48000;

/// 入出力する映像の形式 (画像サイズ・周波数・表示の縦横比)。
/// テレビ方式 ([`Standard`]) のフィールドのほか、MUSE (ハイビジョン) のフレームにも使う
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    /// 画像の (幅, 高さ) [画素] (画素は正方とは限らない)
    pub size: (usize, usize),
    /// 周波数 (分子, 分母) [Hz]
    pub rate: (u32, u32),
    /// 表示の縦横比 (横, 縦)
    pub aspect: (u32, u32),
}

impl VideoFormat {
    /// テレビ方式の 1 フィールド (4:3)
    pub fn of(tv: &Standard) -> Self {
        Self {
            size: tv.image_size(),
            rate: tv.field_rate_ratio,
            aspect: (4, 3),
        }
    }

    /// ffmpeg に渡す周波数 (例: NTSC は "60000/1001")
    pub fn rate_arg(&self) -> String {
        let (n, d) = self.rate;
        format!("{n}/{d}")
    }

    /// 1 フレームの時間
    pub fn period(&self) -> std::time::Duration {
        let (n, d) = self.rate;
        std::time::Duration::from_nanos(1_000_000_000 * d as u64 / n as u64)
    }
}
