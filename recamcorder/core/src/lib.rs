//! reCamcorder: everything about the camcorder that does not depend on a game.
//!
//! - [`camera`]: the zoom, the hand that holds it, the stabiliser, autofocus,
//!   exposure, lamps and display. The host reports how the player moves once per
//!   frame and gets back how to draw the view.
//! - [`engine`]: records the drawn picture on a simulated tape (RARVS) on
//!   threads of its own and hands back what the tape gives.
//! - [`mic`] and [`sound`]: the microphone and the sound track.
//!
//! Hosts: `recamcorder/gmod` links this crate; others use the C ABI of
//! `recamcorder/ffi`.

pub mod camera;
pub mod engine;
pub mod machine;
pub mod mic;
mod motor;
pub mod params;
mod shock;
pub mod sound;
