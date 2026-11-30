//! PAL-specific GPU shader helpers.
//!
//! The composite codec (`rarvs-composite`) owns the PAL CPU color math because the
//! shared encoder/receiver calls it; this crate owns the matching Slang module
//! (`shaders/pal.slang`) and exposes it to build tooling.

/// PAL の色処理・バースト・アイデントの Slang モジュール。
pub const PAL_SLANG: &str = include_str!("../shaders/pal.slang");

pub use rarvs_composite::pal::*;
