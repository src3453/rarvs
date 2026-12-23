//! ライブ入力の共通部分 (ウィンドウ / NDI / Spout、macOS のカメラ)。
//!
//! 最新のフレームをフィールド周波数で ffmpeg に流し、切り抜き・縮小・RGB24 変換をさせる。

use crate::ffmpeg::{FrameStream, ScalingMethod, StreamFrame, VideoFormat, command, ffmpeg_path};
use rarvs_ntsc::RgbFrame;
use rarvs_ntsc::params::SourceFit;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::time::Instant;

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

/// ffmpeg を作り直す条件になる入力の形式
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    size: (u32, u32),
    pix_fmt: &'static str,
    dar: Option<f32>,
}

/// 生フレームを受けて縮小・RGB24 に変換する ffmpeg。入力の形式が変わったら作り直す
struct Scaler {
    child: Child,
    stdin: Option<ChildStdin>,
    shape: Shape,
}

impl Scaler {
    fn spawn(
        shape: Shape,
        scaling: ScalingMethod,
        fit: SourceFit,
        fmt: VideoFormat,
        tx: SyncSender<StreamFrame>,
        lossy: bool,
    ) -> Result<Self, String> {
        let (iw, ih) = fmt.size;
        let (n, d) = fmt.rate;
        let mut vf = crate::ffmpeg::scale_filter(fit, fmt.size, fmt.aspect, scaling);
        if let Some(dar) = shape.dar {
            vf = format!("setdar=dar={dar:.6}:max=1000,{vf}");
        }
        let mut cmd = command(&ffmpeg_path());
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        cmd.args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            shape.pix_fmt,
            "-s",
            &format!("{}x{}", shape.size.0, shape.size.1),
            "-framerate",
            &format!("{n}/{d}"),
            "-i",
            "-",
            "-vf",
            &vf,
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
        let stdin = child.stdin.take();
        let mut stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                crate::debuglog::push("ffmpeg live", &line);
            }
        });
        std::thread::spawn(move || {
            let bytes = iw * ih * 3;
            loop {
                let mut buf = vec![0u8; bytes];
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                let frame = StreamFrame::Rgb(RgbFrame::from_raw(iw, ih, buf).unwrap());
                let r = if lossy {
                    !matches!(tx.try_send(frame), Err(TrySendError::Disconnected(_)))
                } else {
                    tx.send(frame).is_ok()
                };
                if !r {
                    break;
                }
            }
        });
        Ok(Self { child, stdin, shape })
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 入力を止めるためのもの (FrameStream が持つ)
struct Pump {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Pump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `crop` = (x, y, 幅, 高さ) は左上から。幅・高さとも 0 なら全体
pub fn open_stream(
    mut input: impl LiveSource + 'static,
    crop: (u32, u32, u32, u32),
    scaling: ScalingMethod,
    fit: SourceFit,
    lossy: bool,
    fmt: VideoFormat,
) -> Result<FrameStream, String> {
    let (cx, cy, cw, ch) = crop;
    if (cw == 0) != (ch == 0) {
        return Err("クロップ幅と高さは 1 以上にしてください".into());
    }
    let (tx, rx) = sync_channel::<StreamFrame>(2);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let thread = std::thread::Builder::new()
        .name("vhs-live-in".into())
        .spawn(move || {
            let period = fmt.period();
            let mut next = Instant::now();
            let mut scaler: Option<Scaler> = None;
            let mut buf = Vec::new();
            while !stop2.load(Ordering::Relaxed) && !input.closed() {
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                }
                next = (next + period).max(Instant::now() - period);
                let Some(f) = input.latest() else {
                    continue;
                };
                // 切り抜き (はみ出す分は詰める)
                let (x, y, w, h) = if cw == 0 {
                    (0, 0, f.width, f.height)
                } else {
                    let x = cx.min(f.width.saturating_sub(1));
                    let y = cy.min(f.height.saturating_sub(1));
                    (x, y, cw.min(f.width - x), ch.min(f.height - y))
                };
                if w == 0 || h == 0 {
                    continue;
                }
                // 奇数幅の rawvideo も扱えるが、縮小フィルタの都合で偶数に揃える
                let (w, h) = ((w & !1).max(2).min(f.width), (h & !1).max(2).min(f.height));
                let shape = Shape {
                    size: (w, h),
                    pix_fmt: f.pix_fmt,
                    dar: f.dar,
                };
                if scaler.as_ref().is_none_or(|s| s.shape != shape) {
                    // 新しい ffmpeg を起動する前に古いものを止める
                    drop(scaler.take());
                    match Scaler::spawn(shape, scaling, fit, fmt, tx.clone(), lossy) {
                        Ok(s) => scaler = Some(s),
                        Err(e) => {
                            crate::debuglog::push("live", &e);
                            break;
                        }
                    }
                }
                buf.clear();
                let stride = f.width as usize * 4;
                for r in y..y + h {
                    let s = r as usize * stride + x as usize * 4;
                    buf.extend_from_slice(&f.data[s..s + w as usize * 4]);
                }
                let s = scaler.as_mut().unwrap();
                if s.stdin.as_mut().is_none_or(|i| i.write_all(&buf).is_err()) {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(FrameStream::from_parts(
        rx,
        Box::new(Pump {
            stop,
            thread: Some(thread),
        }),
    ))
}
