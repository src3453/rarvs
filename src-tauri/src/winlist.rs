//! キャプチャできるトップレベルウィンドウの一覧 (Windows / macOS)

pub use rarvs_livein::winlist::WindowInfo;

#[cfg(target_os = "macos")]
pub use crate::maccap::list_windows;
#[cfg(not(target_os = "macos"))]
pub use rarvs_livein::winlist::list_windows;
