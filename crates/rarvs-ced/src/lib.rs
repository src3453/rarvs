//! RCA SelectaVision CED (Capacitance Electronic Disc) の物理シミュレーション。
//!
//! 信号の流れ:
//! ```text
//! 入力 RGB ─ mastering: Y/C くし形 ─ 埋め込み副搬送波 (1.534 MHz) ─ プリエンファシス ─ DAXI
//!          ─ groove:    ビデオ FM + 音声搬送波 → 溝底の凹凸 h(x) [m] + 表面粗さ
//!          ─ stylus:    針の接触力学 (反り・うねり・ゴミ・溝飛び) → 電極の浮き [m]
//!          ─ pickup:    電極と溝の間の静電容量 → 915 MHz 共振回路 → FM RF
//!          ─ player:    等化 ─ FM 復調 ─ 欠陥検出と 1H 置換 ─ くし形 ─ 3.58 MHz へ変換
//!          ─ timebase:  アームストレッチャー + 色の PLL ─▶ コンポジット ─▶ 受像機
//! ```
//!
//! 数値の出典と、文献にない仮定の一覧は `docs/ced.md`。音声は復調しない
//! (音声搬送波は映像への妨害を再現するためだけに記録する)。

pub mod daxi;
mod dsp;
pub mod format;
pub mod groove;
mod mastering;
pub mod params;
mod pickup;
mod player;
mod sim;
pub mod stylus;
pub mod timebase;

pub use format::CedFormat;
pub use params::{
    CedAudioCarriers, CedChannelParams, CedDefectParams, CedDiscParams, CedParams, CedPlayerParams,
    CedStylusParams,
};
pub use sim::{CedSim, CedStats};
