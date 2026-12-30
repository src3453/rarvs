//! rarvs-betacam: ベータカム / ベータカム SP (IEC 60961, type L Mode I / Mode II) のシミュレータ。
//!
//! 家庭用のベータマックスとはカセットの形が近いだけで、記録方式が違う。低域変換クロマは使わず、
//! 輝度と色差を別々のヘッドで 2 本のトラックに FM 記録する (コンポーネント記録)。
//!
//! - Y トラック: 同期付きの輝度をそのまま FM 記録する
//! - C トラック: R-Y と B-Y をそれぞれ時間軸で 1/2 に圧縮し、1 ラインの前半と後半に並べた CTDM
//!   (Compressed Time Division Multiplex) 信号を FM 記録する
//!
//! 色副搬送波がないのでドットクロール・クロスカラー・色相の揺れは出ない。再生機はデジタル TBC を内蔵し、
//! 2 本のトラックの時間軸を別々に直してから CTDM を伸張する。
//!
//! - [`params`] — ベータカムだけの設定
//! - [`ctdm`] — C トラックの 1 ラインの配置と、圧縮・伸張
//! - FM の記録・再生は [`rarvs_fm_core::envelope`]
//! - [`sim`] — 記録 → テープ → 再生 (TBC・ドロップアウト補償)
//!
//! 出典と、文献にない値の仮定は `docs/betacam.md` を参照。

pub mod ctdm;
pub mod params;
pub mod sim;

pub use ctdm::CtdmLayout;
pub use params::BetacamParams;
pub use sim::{BetacamSim, TapeConfig};
