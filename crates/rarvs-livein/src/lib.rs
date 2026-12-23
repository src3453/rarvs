//! ほかのアプリやネットワークの映像・音声を、その場で受け取る (ウィンドウ / NDI / Spout2)。NDI と Spout2 は送信もできる。
//!
//! 取り込んだままの絵 ([`RawFrame`]) を渡すところまでを受け持つ。大きさを合わせるのは使う側で行う。

use std::sync::{Arc, OnceLock};

#[cfg(windows)]
pub mod audio;
pub mod ndi;
#[cfg(windows)]
pub mod spout;
#[cfg(windows)]
pub mod wgc;
pub mod winlist;

/// 音声のサンプリング周波数
pub const AUDIO_RATE: u32 = 48000;

/// ウィンドウの大きさを、拡大率を掛けない実際の画素で扱うようにする (ウィンドウの取り込み位置がずれないように)。
/// 自分のウィンドウを作らないプログラムが、はじめに 1 回呼ぶ
#[cfg(windows)]
pub fn use_real_pixels() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// プロセスが終わるまで COM を使える状態に保つ。
/// 取り込みのスレッドが最後の 1 本だと、その終わりに COM が片付いて、OS のスレッドで動いているコールバックが落ちる
#[cfg(windows)]
fn keep_com() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
    });
}

static LOG: OnceLock<fn(&str, &str)> = OnceLock::new();

/// 途中で起きたことの知らせ先 (出どころ、内容)。決めなければ標準エラーに出す
pub fn set_log(f: fn(&str, &str)) {
    let _ = LOG.set(f);
}

fn log(source: &str, text: &str) {
    match LOG.get() {
        Some(f) => f(source, text),
        None => eprintln!("[{source}] {text}"),
    }
}

/// 取り込んだフレーム (4 バイト/画素、行の詰め物なし)
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    /// ffmpeg の画素形式 ("bgra" / "rgba")
    pub pix_fmt: &'static str,
    /// 表示の縦横比 (横 / 縦)。None なら正方画素
    pub dar: Option<f32>,
    pub data: Vec<u8>,
}

/// ライブ入力。フィールドごとに 1 回 [`Self::latest`] を呼ぶ
pub trait LiveSource: Send {
    /// 今の最新のフレーム。新しいものがなければ前と同じものを返す (まだ 1 枚もなければ None)
    fn latest(&mut self) -> Option<Arc<RawFrame>>;
    /// もうフレームが来ない (入力を終える)
    fn closed(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// 表示の縦横比
    pub aspect: (u32, u32),
    /// 周波数 (分子, 分母)
    pub rate: (u32, u32),
}

/// 映像と音声の送信先
pub trait Sink {
    fn video(&mut self, info: &VideoInfo, rgba: &[u8]) -> Result<(), String>;
    /// 48 kHz ステレオ (インターリーブ)
    fn audio(&mut self, _stereo: &[f32]) {}
    /// 絵が来ないとき、最後の絵を送り直すか
    fn repeats(&self) -> bool {
        false
    }
}
