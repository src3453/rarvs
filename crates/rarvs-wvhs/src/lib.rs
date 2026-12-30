//! wvhs: W-VHS (日本ビクター, 1994) の HD モード (ハイビジョン記録) のシミュレータ。
//!
//! 出典は 磯部ほか「家庭用ハイビジョン VTR『W-VHS』の技術開発」(テレビジョン学会技術報告 Vol.18 No.20)。
//! ハイビジョンのベースバンド信号 (Y, Pb, Pr) を、フィールド内の奇数・偶数ラインで 2 チャンネルに分け、
//! それぞれを NTSC と同じライン周波数の TCI 信号 (色差 → 輝度の時間軸圧縮多重) にして 2 トラックへ同時に FM 記録する。
//!
//! - [`format`] — 論文の数値 (クロック、ライン構成、TCI の区間、レベル、FM 搬送波、エンファシス)
//! - [`signal`] — 画像・TCI 信号の型、色変換、再標本化、水平・テンポラル・エンファシス
//! - [`encoder`] — 画像 → 2 トラックの TCI 信号
//! - [`tape`] — 2 トラックの FM 記録・再生 (`rarvs-fm-core` と `rarvs-magnetic-core` を利用)
//! - [`decoder`] — TCI 信号 → 画像
//!
//! 計画と、論文にない値の仮定は `docs/wvhs-implementation-plan.md` を参照。

pub mod decoder;
pub mod encoder;
pub mod format;
pub mod signal;
pub mod tape;

pub use decoder::{Decoder, DecoderConfig};
pub use encoder::{Encoder, EncoderConfig};
pub use signal::{Picture, TciField, TemporalEmphasis};
pub use tape::{Tape, TapeConfig};
