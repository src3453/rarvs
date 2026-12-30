//! コンポジット映像信号 (NTSC / PAL) の共有型・符号化・受信・OSD の差し込みと GPU ホスト。
//!
//! 信号の流れ:
//! ```text
//! RgbFrame / LinearFrame(HDR) / VideoFrame / YiqFrame ─ encoder ─▶ Field(4fsc) ─ decoder ─▶ RgbaFrame
//! ```
//!
//! このクレートは信号形式そのものを扱い、テープ・RF・TBC・キャプチャなどの効果や
//! 製品パイプラインは持たない。`rarvs-ntsc` と `rarvs-pal` はここに依存する。

pub mod cable;
pub mod clock;
pub mod component;
pub mod decoder;
pub mod encoder;
pub mod field;
pub mod frame;
mod killer;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod nr;
pub mod osd;
pub mod pal;
pub mod params;
pub mod pattern;
pub mod rawout;
pub mod teletext;
pub mod vbi;
pub mod whitepoint;

/// `timing` と `raster` は `rarvs-core` から再エクスポート
pub mod timing {
    pub use rarvs_core::timing::*;
}
pub mod raster {
    pub use rarvs_core::raster::*;
}

pub use frame::{Field, YiqFrame};
pub use rarvs_core::video::{LinearFrame, RgbFrame, RgbaFrame, VideoFrame};
pub use timing::{Standard, TvStandard};
#[cfg(feature = "gpu")]
pub use gpu::{CompositeParams, GpuComposite, GpuContext};
#[cfg(feature = "gpu")]
pub use {bytemuck, wgpu};
