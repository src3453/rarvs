//! Video CD 2.0 のシミュレーション。
//!
//! - 映像は実際の MPEG-1 エレメンタリストリーム (352×240 / 352×288、1.152 Mbps)
//! - MPEG-1 System のパック / PES に多重化し、CD-ROM XA Mode 2 Form 2 の
//!   2324 バイトセクターに載せる
//! - ディスクの傷・読み取り誤りを与え、デマルチプレクサと MPEG-1 デコーダで復号する
//! - プレイヤーの YCbCr → RGB 出力まで
//!
//! 音声は符号化しない。既に MPEG-1 Layer II のフレームがある場合は
//! [`system::Muxer::mux_audio`] で同じパック列に載せられる。

pub mod disc;
pub mod system;

mod player;
mod sim;

pub use disc::{Disc, DiscParams};
pub use rarvs_mpeg1::{CodecFormat, PictureKind, Yuv420};
pub use sim::{VcdFormat, VcdSim, VcdStats};
pub use system::{Muxer, Packet, VideoAssembler, demux};

use serde::{Deserialize, Serialize};

impl From<&VcdParams> for rarvs_mpeg1::EncodeParams {
    fn from(p: &VcdParams) -> Self {
        Self {
            bitrate_kbps: p.bitrate_kbps,
            gop_frames: p.gop_frames,
            motion_search: p.motion_search,
            b_frames: p.b_frames,
            rate_control: p.rate_control,
            // Video CD は規格どおり目標ビットレート制御のみ
            fixed_q: None,
        }
    }
}

/// Video CD の映像符号化とディスクのパラメータ。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VcdParams {
    /// Video CD の経路を使う
    pub enabled: bool,
    /// 映像の目標ビットレート [kbps]。Video CD 2.0 は 1152
    pub bitrate_kbps: f32,
    /// GOP 長 [フレーム]
    pub gop_frames: u32,
    /// 動き探索範囲 [画素]
    pub motion_search: u32,
    /// アンカー間に挟む B フレーム数
    pub b_frames: u32,
    /// レート制御の追従 (0 = 遅い、1 = 速い)
    pub rate_control: f32,
    /// 復号できないマクロブロックを前のフレームで埋める
    pub concealment: bool,
    /// ディスクの読み取り誤り
    pub disc: DiscParams,
}

impl Default for VcdParams {
    fn default() -> Self {
        Self {
            enabled: false,
            bitrate_kbps: 1152.0,
            gop_frames: 15,
            motion_search: 8,
            b_frames: 2,
            rate_control: 0.5,
            concealment: true,
            disc: DiscParams::default(),
        }
    }
}
