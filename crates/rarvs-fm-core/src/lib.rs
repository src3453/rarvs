//! FM の記録・再生チャネル、検波、ヘッドの損失。テープとディスクの各フォーマットが共通に使う。
//!
//! - [`fm`] — RF の波形そのものを計算する [`FmChannel`] (VHS 系・W-VHS)。検波方式は [`demod`]
//! - [`envelope`] — 搬送波の複素包絡線で計算する [`envelope::Channel`] (ベータカム・1 インチ Type C・LaserDisc)
//! - [`cycles`] — 位相を周で数える変調と弁別 (CED。記録と再生の間は溝と針の計算なので、部品だけを置く)
//! - [`head`] — ヘッドの損失と FIR の設計
//!
//! 媒体の欠陥・走行系・時間軸は持たない (テープは `rarvs-tape`、ディスクは各フォーマットのクレート)。

pub mod cycles;
pub mod demod;
pub mod envelope;
pub mod fm;
pub mod head;

pub use demod::FmDemod;
pub use fm::{FmChannel, FmConfig, rf_len};
pub use head::{Fir, design_fir, playback_loss, spacing_kernel, spacing_loss};
pub use rarvs_core::{filter, rng, simd, timing};
pub use rarvs_magnetic_core as magnetic;

/// One dropout interval on a recorded line: start, end, and tape spacing.
pub type Dropout = (usize, usize, f32);

/// Number of samples used to ramp spacing loss at a dropout edge.
/// Where intervals touch or overlap the deeper one wins, so a flaw can be given as a staircase of intervals.
pub const DROPOUT_EDGE: usize = 6;
