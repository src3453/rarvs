//! LaserDisc (LaserVision) のシミュレーション。
//!
//! 信号の流れ:
//! ```text
//! 入力 RGB ─ encoder ─▶ コンポジット (4fsc)
//!          ─ VBI (24/40-bit) ─ プリエンファシス ─▶ ビデオ FM
//!          ─ ディスク欠陥 (Disc Rot / ゴミ / 傷) ─ 再生 EQ ─ 復調
//!          ─ ディエンファシス ─ DOC ─ TBE ─ TBC ─▶ 受像機
//! ```
//!
//! 対象はプログラム領域の連続再生のみ。リードイン/アウト、シーク、スチル、
//! 音声の復調 (AFM/CX/EFM) は実装しない。音声モードはステータスコードにだけ反映する。
//!
//! 数値の出典は IEC 60857:1986 + Amd 2 (NTSC)、IEC 60856:1986 + Amd 2 (PAL)、
//! 金丸「レーザディスクの規格」テレビジョン学会誌 45-12。GPL の実装
//! (ld-decode / videosynth) のコード・表・コメントは使っていない。

pub mod disc;
pub mod format;
pub mod params;
pub mod signal;
pub mod reader;
mod sim;
pub mod vbi;

pub use format::{LdFormat, LdTime};
pub use params::{
    LdAudioMode, LdChannelParams, LdDefectParams, LdDiscParams, LdDiscSize, LdDiscType, LdParams,
    LdSide,
};
pub use reader::{LdAddress, LdCode, LdReader};
pub use sim::{LdSim, LdStats};
