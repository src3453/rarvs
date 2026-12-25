//! Stands in for the game: a Direct3D 9 window that draws into the two render
//! targets the way the Lua add-on does, checks that the picture makes the round
//! trip, and prints the timings.
//!
//!   cargo run -p recam-gmod --example mock_host --release -- [out.png] [ex]

#[cfg(windows)]
#[path = "windows.rs"]
mod host;

fn main() {
    #[cfg(windows)]
    host::main();
}
