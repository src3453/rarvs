//! VHS デッキ本体の動作音。
//!
//! 音の計算だけを持ち、出力デバイスには触れない。設計は docs/deck-sound-design.md。

pub mod assets;
pub mod deck;
pub mod grain;
pub mod layers;
mod lowpass;
pub mod wav;

/// 素材と出力のサンプルレート [Hz]
pub const SAMPLE_RATE: u32 = 48_000;
