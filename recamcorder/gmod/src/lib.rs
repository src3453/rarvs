//! Garry's Mod client module of reCamcorder (`gmcl_recamcorder_win64.dll`).
//!
//! The Lua add-on next to this crate draws the finished game picture into a
//! render target of a size nothing else uses. This module watches the game's
//! Direct3D 9 device for that size, reads the picture back, has it recorded by
//! `recam_core::engine` on the CPU, and copies the newest result into a second
//! render target, which the add-on draws over the screen. The camcorder itself
//! is `recam_core::camera`.

#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
pub mod hook;
#[cfg(all(windows, target_pointer_width = "64"))]
mod lua;
