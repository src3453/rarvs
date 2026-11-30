//! MPEG-1 (ISO/IEC 11172-2) の I/P/B フレーム符号化と復号。
//!
//! Video CD の映像は MPEG-1、4:2:0、352×240 (NTSC) / 352×288 (PAL)。
//! 動き補償はフレーム予測のみで、半画素精度を持つ。MPEG-2 の拡張
//! (sequence/picture coding extension、フィールド予測、4:2:2、代替スキャン) は使わない。
//!
//! DCT 係数の VLC 表は MPEG-1 固有のもの (MPEG-2 とは別) を使う。
//! MPEG-2 と共通の VLC (DC 差分・アドレス・CBP・動きベクトル・マクロブロック型) は
//! `rarvs-mpeg2` の実装を共有する。

pub mod decode;
pub mod encode;
pub mod tables;
pub mod vlc;

pub use decode::{DecodeStats, DecodedFrame, Decoder};
pub use encode::{EncodedFrame, Encoder, MotionVector};
pub use rarvs_mpeg2::{CodecFormat, PictureKind, Yuv420};

/// 符号化の制御パラメータ。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EncodeParams {
    /// 映像の目標ビットレート [kbps]。Video CD は 1152
    pub bitrate_kbps: f32,
    /// GOP 長 [フレーム]
    pub gop_frames: u32,
    /// P/B フレームの動き探索範囲 [画素]
    pub motion_search: u32,
    /// アンカー間に挟む B フレームの枚数 (0 = I/P のみ)
    pub b_frames: u32,
    /// レート制御の追従 (0 = 遅い、1 = 速い)
    pub rate_control: f32,
    /// 固定 Q モード。Some(q) なら目標ビットレートの代わりに Q を直接使う (1..=31)
    pub fixed_q: Option<u32>,
}

impl Default for EncodeParams {
    fn default() -> Self {
        Self {
            bitrate_kbps: 1152.0,
            gop_frames: 15,
            motion_search: 8,
            b_frames: 2,
            rate_control: 0.5,
            fixed_q: None,
        }
    }
}
