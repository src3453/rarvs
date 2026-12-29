//! 文字放送 (JTES) チューナーのシミュレーター。
//!
//! 映像信号から取り出したパケットを 1 フィールドずつ入れると、選んだ番組・ページの画面と、付加音 (MUSCOT) の
//! 音を出す。受信と画面は `rarvs-jtes` / `rarvs-composite`、発音は ymfm の YM2413 (OPLL)。
//!
//! - [`tuner`] — 番組番号の入力・ページめくりと、受信・画面・音の進行
//! - [`synth`] — 付加音の演奏 (パートの割り当て、時刻、出力レートへの変換)
//! - [`opll`] — 音色・音高・音の強さから YM2413 のレジスタへの対応
//! - [`filter`] — 音声出力のフィルター
//! - [`source`] — 信号ファイル (.s8) と生ダンプ (packet34) の読み込み

pub mod filter;
pub mod opll;
pub mod source;
pub mod synth;
pub mod tuner;

pub use synth::{Profile, Synth};
pub use tuner::{Key, Tuner};
