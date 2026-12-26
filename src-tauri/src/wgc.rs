//! ウィンドウキャプチャ ([`rarvs_livein::wgc`]) を、処理に流す入力として開く。

use crate::ffmpeg::{FrameStream, ScalingMethod, VideoFormat};
pub use rarvs_livein::wgc::{WindowCapture, resolve_window, window_pid};

/// `crop` = (x, y, 幅, 高さ) はクライアント領域の左上から。幅・高さとも 0 なら全体
pub fn open_stream(
    handle: u64,
    crop: (u32, u32, u32, u32),
    scaling: ScalingMethod,
    fit: rarvs_ntsc::params::SourceParams,
    lossy: bool,
    fmt: VideoFormat,
) -> Result<FrameStream, String> {
    crate::livein::open_stream(WindowCapture::start(handle)?, crop, scaling, fit, lossy, fmt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 実在のウィンドウが必要:
    /// `VHS_TEST_WINDOW=タイトル VHS_TEST_OUT=out.png cargo test -p rarvs-gui wgc -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn captures_window_by_title() {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
        let title = std::env::var("VHS_TEST_WINDOW").expect("VHS_TEST_WINDOW");
        let h = resolve_window(&title, None).unwrap();
        println!("hwnd {h:#x} pid {}", window_pid(h));
        let tv = rarvs_ntsc::Params::default().tv();
        let stream = open_stream(
            h,
            (0, 0, 0, 0),
            ScalingMethod::Area,
            Default::default(),
            false,
            VideoFormat::of(tv),
        )
        .unwrap();
        let t = Instant::now();
        let mut n = 0;
        let mut last = None;
        while t.elapsed() < Duration::from_secs(2) {
            if let Ok(f) = stream.rx.recv_timeout(Duration::from_millis(500)).map(crate::ffmpeg::StreamFrame::into_rgb) {
                n += 1;
                last = Some(f);
            }
        }
        println!("{n} frames in 2 s");
        assert!(n > 60, "{n}");
        let f = last.unwrap();
        let mean = f.data.iter().map(|&b| b as u64).sum::<u64>() / f.data.len() as u64;
        println!("mean {mean}");
        if let Ok(out) = std::env::var("VHS_TEST_OUT") {
            image::RgbImage::from_raw(f.width as u32, f.height as u32, f.data.clone())
                .unwrap()
                .save(out)
                .unwrap();
        }
        assert!(mean > 5, "真っ黒");
    }
}
