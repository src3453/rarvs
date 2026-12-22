//! 処理した映像・音声をほかのアプリへ送る (NDI / Spout)。
//!
//! 送信は出力ごとのスレッドで行い、エンジンは最新のフレームを置くだけにする。
//! 送信が遅れたら古いフレームは捨てる。

use rayon::prelude::*;
use std::collections::VecDeque;
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 一時停止などで絵が来ないときに、最後の絵を送り直す間隔 (途中からつないだ受け手にも絵を出すため)
const REPEAT: Duration = Duration::from_millis(500);
/// 溜めておく音声の上限 [ブロック]
const MAX_AUDIO: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// 表示の縦横比
    pub aspect: (u32, u32),
    /// 周波数 (分子, 分母)
    pub rate: (u32, u32),
}

/// 送信先
pub trait Sink {
    fn video(&mut self, info: &VideoInfo, rgba: &[u8]) -> Result<(), String>;
    /// 48 kHz ステレオ (インターリーブ)
    fn audio(&mut self, _stereo: &[f32]) {}
    /// 絵が来ないとき、最後の絵を送り直すか
    fn repeats(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    Ndi,
    Spout,
}

/// 送信中の出力 (画面に出す)
#[derive(Clone, Debug, serde::Serialize)]
pub struct OutputInfo {
    pub kind: OutputKind,
    pub name: String,
}

#[derive(Default)]
struct Slot {
    frame: Option<(VideoInfo, Vec<u8>)>,
    /// 使い終わったバッファ
    spare: Vec<u8>,
    /// 送る時刻と音声
    audio: VecDeque<(Instant, Vec<f32>)>,
    stop: bool,
    error: Option<String>,
}

#[derive(Default)]
struct Inbox {
    slot: Mutex<Slot>,
    wake: Condvar,
}

struct Output {
    info: OutputInfo,
    inbox: Arc<Inbox>,
    thread: Option<JoinHandle<()>>,
}

impl Output {
    /// `make` は送信先と、実際に付いた名前を返す (送信のスレッドで呼ぶ)
    fn start<S: Sink>(
        kind: OutputKind,
        square: bool,
        make: impl FnOnce() -> Result<(S, String), String> + Send + 'static,
    ) -> Result<Self, String> {
        let inbox = Arc::new(Inbox::default());
        let (tx, rx) = channel();
        let ib = inbox.clone();
        let thread = std::thread::Builder::new()
            .name("vhs-output".into())
            .spawn(move || match make() {
                Ok((sink, name)) => {
                    let _ = tx.send(Ok(name));
                    if let Err(e) = run(sink, square, &ib) {
                        ib.slot.lock().unwrap().error = Some(e);
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let name = rx
            .recv()
            .map_err(|_| "送信のスレッドが止まりました".to_string())??;
        Ok(Self {
            info: OutputInfo { kind, name },
            inbox,
            thread: Some(thread),
        })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.inbox.slot.lock().unwrap().stop = true;
        self.inbox.wake.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(mut sink: impl Sink, square: bool, inbox: &Inbox) -> Result<(), String> {
    let mut last: Option<(VideoInfo, Vec<u8>)> = None;
    let mut resized = Vec::new();
    let mut sent = Instant::now();
    loop {
        let (frame, audio) = {
            let mut s = inbox.slot.lock().unwrap();
            loop {
                if s.stop {
                    return Ok(());
                }
                let now = Instant::now();
                let due = s.audio.iter().take_while(|(t, _)| *t <= now).count();
                let audio: Vec<_> = s.audio.drain(..due).map(|(_, a)| a).collect();
                let frame = s.frame.take();
                let repeat = (last.is_some() && sink.repeats()).then(|| sent + REPEAT);
                if frame.is_some() || !audio.is_empty() || repeat.is_some_and(|t| t <= now) {
                    break (frame, audio);
                }
                let next = s.audio.front().map(|(t, _)| *t).into_iter().chain(repeat).min();
                s = match next {
                    Some(t) => inbox.wake.wait_timeout(s, t - now).unwrap().0,
                    None => inbox.wake.wait(s).unwrap(),
                };
            }
        };
        for a in &audio {
            sink.audio(a);
        }
        let fresh = frame.is_some();
        if let Some(f) = frame
            && let Some((_, old)) = last.replace(f)
        {
            inbox.slot.lock().unwrap().spare = old;
        }
        if let Some((info, rgba)) = &last
            && (fresh || (sink.repeats() && sent.elapsed() >= REPEAT))
        {
            let width = if square { square_width(info) } else { info.width };
            if width == info.width {
                sink.video(info, rgba)?;
            } else {
                resize_width(rgba, info.width as usize, width as usize, &mut resized);
                sink.video(&VideoInfo { width, ..*info }, &resized)?;
            }
            sent = Instant::now();
        }
    }
}

/// 高さを変えずに正方画素にしたときの幅 (NTSC の 754×480 なら 640)
fn square_width(v: &VideoInfo) -> u32 {
    let w = (v.height as f64 * v.aspect.0 as f64 / v.aspect.1 as f64 / 2.0).round() as u32 * 2;
    if w.abs_diff(v.width) <= 2 { v.width } else { w.max(2) }
}

/// RGBA の幅だけを変える (走査線は混ぜない)。縮めるときは縮小率に合わせて広く平均する
fn resize_width(src: &[u8], sw: usize, dw: usize, out: &mut Vec<u8>) {
    let scale = sw as f32 / dw as f32;
    let reach = scale.max(1.0);
    // 出力の各画素の (最初の入力画素, 重み)
    let taps: Vec<(usize, Vec<f32>)> = (0..dw)
        .map(|x| {
            let c = (x as f32 + 0.5) * scale - 0.5;
            let lo = (c - reach).ceil().max(0.0) as usize;
            let hi = ((c + reach).floor() as usize).min(sw - 1);
            let mut w: Vec<f32> = (lo..=hi).map(|i| (1.0 - (i as f32 - c).abs() / reach).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            w.iter_mut().for_each(|v| *v /= sum);
            (lo, w)
        })
        .collect();
    out.resize(src.len() / sw * dw, 0);
    out.par_chunks_exact_mut(dw * 4)
        .zip(src.par_chunks_exact(sw * 4))
        .for_each(|(o, s)| {
            for (px, (lo, w)) in o.chunks_exact_mut(4).zip(&taps) {
                let mut a = [0.0f32; 3];
                for (p, w) in s[lo * 4..].chunks_exact(4).zip(w) {
                    for c in 0..3 {
                        a[c] += p[c] as f32 * w;
                    }
                }
                for c in 0..3 {
                    px[c] = (a[c] + 0.5) as u8;
                }
                px[3] = 255;
            }
        });
}

/// 送信中の出力 (種類ごとに 1 つまで)
#[derive(Default)]
pub struct Outputs(Mutex<Vec<Output>>);

impl Outputs {
    /// 送信を始める (同じ種類を送信中なら止めてから)。`square` なら正方画素に直して送る
    pub fn start(&self, kind: OutputKind, name: &str, square: bool) -> Result<OutputInfo, String> {
        self.stop(kind);
        let name = match name.trim() {
            "" => "RARVS".to_string(),
            n => n.to_string(),
        };
        let out = match kind {
            OutputKind::Ndi => Output::start(kind, square, move || {
                crate::ndi::Sender::create(&name).map(|s| (s, name))
            }),
            #[cfg(windows)]
            OutputKind::Spout => Output::start(kind, square, move || {
                let s = crate::spout::Sender::create(&name)?;
                let name = s.name();
                Ok((s, name))
            }),
            #[cfg(not(windows))]
            OutputKind::Spout => Err("Spout は Windows でのみ利用できます".into()),
        }?;
        let info = out.info.clone();
        self.0.lock().unwrap().push(out);
        Ok(info)
    }

    pub fn stop(&self, kind: OutputKind) {
        let old: Vec<Output> = {
            let mut v = self.0.lock().unwrap();
            let (old, keep) = v.drain(..).partition(|o| o.info.kind == kind);
            *v = keep;
            old
        };
        // スレッドの終わりを待つので、ロックを離してから捨てる
        drop(old);
    }

    pub fn stop_all(&self) {
        let old = std::mem::take(&mut *self.0.lock().unwrap());
        drop(old);
    }

    pub fn list(&self) -> Vec<OutputInfo> {
        self.0.lock().unwrap().iter().map(|o| o.info.clone()).collect()
    }

    pub fn active(&self) -> bool {
        !self.0.lock().unwrap().is_empty()
    }

    /// 最新のフレームを渡す。送信が失敗して止まった出力があれば外し、その理由を返す
    pub fn push_video(
        &self,
        width: u32,
        height: u32,
        aspect: (u32, u32),
        rate: (u32, u32),
        rgba: &[u8],
    ) -> Option<String> {
        let mut outs = self.0.lock().unwrap();
        let mut error = None;
        outs.retain(|o| {
            let mut buf = {
                let mut s = o.inbox.slot.lock().unwrap();
                if let Some(e) = s.error.take() {
                    error = Some(e);
                    return false;
                }
                std::mem::take(&mut s.spare)
            };
            buf.clear();
            buf.extend_from_slice(rgba);
            let info = VideoInfo { width, height, aspect, rate };
            o.inbox.slot.lock().unwrap().frame = Some((info, buf));
            o.inbox.wake.notify_one();
            true
        });
        error
    }

    /// 処理した音声を渡す (音声の処理は Windows のみ)。`delay` だけ待ってから送る
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn push_audio(&self, stereo: &[f32], delay: Duration) {
        let outs = self.0.lock().unwrap();
        for o in outs.iter().filter(|o| o.info.kind == OutputKind::Ndi) {
            let mut s = o.inbox.slot.lock().unwrap();
            if s.audio.len() < MAX_AUDIO {
                s.audio.push_back((Instant::now() + delay, stereo.to_vec()));
            }
            o.inbox.wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(width: u32, height: u32, aspect: (u32, u32)) -> VideoInfo {
        VideoInfo { width, height, aspect, rate: (60000, 1001) }
    }

    #[test]
    fn square_width_follows_the_screen_aspect() {
        assert_eq!(square_width(&info(754, 480, (4, 3))), 640);
        assert_eq!(square_width(&info(1122, 1032, (16, 9))), 1834);
        // すでに正方画素 (CRT シェーダーの出力) なら変えない
        assert_eq!(square_width(&info(1439, 1080, (4, 3))), 1439);
    }

    #[test]
    fn resize_keeps_flat_color_and_rows() {
        let row = |c: [u8; 4]| c.repeat(754);
        let src = [row([200, 10, 90, 0]), row([0, 255, 7, 255])].concat();
        for dw in [640, 1000] {
            let mut out = Vec::new();
            resize_width(&src, 754, dw, &mut out);
            assert_eq!(out.len(), dw * 2 * 4);
            assert!(out[..dw * 4].chunks(4).all(|p| p == [200, 10, 90, 255]));
            assert!(out[dw * 4..].chunks(4).all(|p| p == [0, 255, 7, 255]));
        }
    }

    struct Probe(std::sync::mpsc::Sender<(VideoInfo, usize)>);
    impl Sink for Probe {
        fn video(&mut self, v: &VideoInfo, rgba: &[u8]) -> Result<(), String> {
            if v.height == 2 {
                return Err("止まった".into());
            }
            self.0.send((*v, rgba.len())).map_err(|e| e.to_string())
        }
        fn repeats(&self) -> bool {
            true
        }
    }

    #[test]
    fn repeats_last_frame_and_reports_failure() {
        let (tx, rx) = channel();
        let outs = Outputs::default();
        let o = Output::start(OutputKind::Ndi, true, move || Ok((Probe(tx), "p".into()))).unwrap();
        outs.0.lock().unwrap().push(o);
        assert_eq!(outs.push_video(754, 480, (4, 3), (60000, 1001), &[0; 754 * 480 * 4]), None);
        for _ in 0..2 {
            let (v, len) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!((v.width, len), (640, 640 * 480 * 4));
        }
        outs.push_video(4, 2, (2, 1), (60, 1), &[0; 32]);
        let t = Instant::now();
        let e = loop {
            if let Some(e) = outs.push_video(4, 2, (2, 1), (60, 1), &[0; 32]) {
                break e;
            }
            assert!(t.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(e, "止まった");
        assert!(!outs.active());
    }
}
