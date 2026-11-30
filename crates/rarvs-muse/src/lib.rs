//! rarvs-muse: MUSE (Multiple Sub-Nyquist Sampling Encoding) アナログハイビジョン方式のシミュレータ。
//!
//! 仕様の基準は ITU-R 勧告 BO.786 Annex 1。コメント中の「§」「Fig.」「Table」は BO.786 の節・図表番号を指す。
//! 計画と規格値の出典は `docs/muse-implementation-plan.md` を参照。
//!
//! 仕様の機械可読化（Phase 0）:
//! - [`clock`] — f_L 倍率による周波数、97.2 MHz 格子上の位置
//! - [`format`] — フレーム構造、ライン内区間、ライン割り当て、信号レベル
//! - [`colorimetry`] — 逆ガンマ、伝送マトリクス、YM/C 伝送ガンマ
//! - [`lattice`] — Fig.3 の標本位相、b1/b9/b10 の位相系列
//! - [`filter`] — Table 2 参照フィルタ
//! - [`control`] — 32 ビット伝送制御信号、(8,4) 拡大ハミング符号
//!
//! 静止画のベースバンド往復（Phase 1）:
//! - [`signal`] — 伝送信号・画像の型、museld の `muse-16` 形式の入出力
//! - [`emphasis`] — 線形・非線形エンファシス
//! - [`interp`] — 補間・周波数変換の部品（規格に記述なし）
//! - [`encoder`] — 画像 → MUSE 信号
//! - [`decoder`] — MUSE 信号 → 画像（静止部・動き部の再構成と混合）
//!
//! 動き適応（Phase 2）:
//! - [`motion`] — 全体動きベクトルの推定、動き情報
//!
//! `rarvs-ntsc` には依存しない。

pub mod clock;
pub mod colorimetry;
pub mod control;
pub mod decoder;
pub mod emphasis;
pub mod encoder;
pub mod filter;
pub mod format;
pub mod interp;
pub mod lattice;
pub mod motion;
pub mod signal;

/// MUSE の Slang GPU 実装と wgpu ホスト。
#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
pub use gpu::{GpuContext, GpuFrameInfo, GpuMuseChain, GpuMuseDecoder, GpuMuseEncoder, MuseInput, Transmission};
