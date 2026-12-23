//! 壁の箱に来る外部の映像と音声: カメラ、ほかのアプリのウィンドウ、NDI、Spout2。
//!
//! 取り込みは入力ごとのスレッドで行い、テレビに合わせた大きさの最新の 1 枚と、少しの音声だけを置いておく。
//! カメラだけは ffmpeg (DirectShow) に読ませる。

use crate::media::{HEIGHT, WIDTH, background, fit_filter, tool};
use rarvs_livein::{LiveSource, RawFrame};
use rarvs_ntsc::RgbFrame;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Camera,
    Window,
    Ndi,
    Spout,
}

/// 選べる入力 1 つ
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    /// ウィンドウのハンドル。ほかの種類では 0
    pub handle: u64,
}

impl Entry {
    /// 同じ入力か。ウィンドウの題は、開いているページなどで変わる
    pub fn same(&self, other: &Entry) -> bool {
        self.handle == other.handle && (self.handle != 0 || self.name == other.name)
    }
}

/// 一覧が作れないわけ
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// この OS では使えない
    Unsupported,
    /// NDI のランタイムがない
    Runtime,
    /// ffmpeg がない
    Ffmpeg,
    /// 一覧を読めない
    Failed,
}

/// 入力を探す。NDI は出そろうまで 2 秒ほど、カメラも少し待つ
pub fn list(kind: Kind) -> Result<Vec<Entry>, Trouble> {
    let named = |names: Vec<String>| names.into_iter().map(|name| Entry { name, handle: 0 }).collect();
    match kind {
        Kind::Ndi => rarvs_livein::ndi::list_sources().map(named).map_err(|_| Trouble::Runtime),
        _ if cfg!(not(windows)) => Err(Trouble::Unsupported),
        Kind::Camera => cameras().map(named),
        Kind::Window => rarvs_livein::winlist::list_windows()
            .map(|all| all.into_iter().map(|w| Entry { name: w.title, handle: w.hwnd }).collect())
            .map_err(|_| Trouble::Failed),
        #[cfg(windows)]
        Kind::Spout => Ok(named(rarvs_livein::spout::list_senders().into_iter().map(|s| s.name).collect())),
        #[cfg(not(windows))]
        Kind::Spout => Err(Trouble::Unsupported),
    }
}

fn cameras() -> Result<Vec<String>, Trouble> {
    let out = background(tool("ffmpeg"))
        .args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .stdin(Stdio::null())
        .output()
        .map_err(|_| Trouble::Ffmpeg)?;
    Ok(camera_names(&String::from_utf8_lossy(&out.stderr)))
}

/// `[in#0 @ …] "名前" (video)` の行から名前を取り出す
fn camera_names(log: &str) -> Vec<String> {
    let name = |l: &str| Some(l.trim_end().strip_suffix("\" (video)")?.split_once('"')?.1.to_owned());
    log.lines().filter_map(name).collect()
}

/// 取り込みの様子
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Live {
    /// 最初の 1 枚を待っている
    #[default]
    Waiting,
    On,
    /// 映っていたものが終わった (ウィンドウが閉じた、カメラが抜けた)
    Lost,
    /// 始められない
    Failed,
}

#[derive(Default)]
struct Slot {
    stop: AtomicBool,
    live: Mutex<Live>,
    frame: Mutex<Option<Arc<RgbFrame>>>,
    /// 48 kHz ステレオ (インターリーブ)
    sound: Mutex<VecDeque<f32>>,
    camera: Mutex<Option<Child>>,
}

impl Slot {
    fn show(&self, f: RgbFrame) {
        *self.frame.lock().unwrap() = Some(Arc::new(f));
        *self.live.lock().unwrap() = Live::On;
    }

    /// もう映らない。絵も消す
    fn end(&self) {
        *self.frame.lock().unwrap() = None;
        let mut l = self.live.lock().unwrap();
        *l = if *l == Live::On { Live::Lost } else { Live::Failed };
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// 音を鳴らし始めるまでに溜める長さと、これより溜まったら詰める長さ [サンプル (左右の組)]
const PRIME: usize = 2400;
const SOUND_MAX: usize = 9600;

/// 動いている取り込み 1 つ。捨てると止まる
pub struct Feed {
    slot: Arc<Slot>,
    primed: bool,
}

impl Drop for Feed {
    fn drop(&mut self) {
        // デッキを待たせないように、スレッドの終わりは待たない
        self.slot.stop.store(true, Ordering::Release);
        if let Some(c) = self.slot.camera.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

impl Feed {
    pub fn start(kind: Kind, entry: Entry) -> Self {
        let slot = Arc::new(Slot::default());
        let (s, e) = (slot.clone(), entry.clone());
        std::thread::spawn(move || {
            if kind == Kind::Camera {
                return watch_camera(&e.name, &s);
            }
            match open(kind, &e) {
                Ok(source) => watch(source, &s),
                Err(why) => {
                    eprintln!("{why}");
                    s.end();
                }
            }
        });
        #[cfg(windows)]
        {
            let s = slot.clone();
            std::thread::spawn(move || listen(kind, entry, &s));
        }
        Self { slot, primed: false }
    }

    pub fn live(&self) -> Live {
        *self.slot.live.lock().unwrap()
    }

    pub fn frame(&self) -> Option<Arc<RgbFrame>> {
        self.slot.frame.lock().unwrap().clone()
    }

    /// 届いた音声を `out` (48 kHz ステレオ) に書く。聞いていないあいだも呼んで、遅れを溜めない
    pub fn sound(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let mut q = self.slot.sound.lock().unwrap();
        if q.len() > SOUND_MAX * 2 {
            // 送り手との時計のずれ
            let extra = q.len() - PRIME * 2;
            q.drain(..extra);
        }
        self.primed |= q.len() >= PRIME * 2;
        if !self.primed {
            return;
        }
        let n = q.len().min(out.len());
        out.iter_mut().zip(q.drain(..n)).for_each(|(o, v)| *o = v);
        self.primed = n == out.len();
    }
}

fn open(kind: Kind, entry: &Entry) -> Result<Box<dyn LiveSource>, String> {
    match kind {
        Kind::Ndi => Ok(Box::new(rarvs_livein::ndi::VideoReceiver::open(&entry.name)?)),
        #[cfg(windows)]
        Kind::Window => Ok(Box::new(rarvs_livein::wgc::WindowCapture::start(entry.handle)?)),
        #[cfg(windows)]
        Kind::Spout => Ok(Box::new(rarvs_livein::spout::Receiver::open(&entry.name)?)),
        _ => Err("unsupported".into()),
    }
}

fn watch(mut source: Box<dyn LiveSource>, slot: &Slot) {
    let period = Duration::from_secs_f64(1.0 / crate::media::FIELD_RATE);
    let mut due = Instant::now();
    let mut last: Option<Arc<RawFrame>> = None;
    while !slot.stopped() {
        if source.closed() {
            return slot.end();
        }
        // 同じ絵なら、縮め直さない
        if let Some(f) = source.latest().filter(|f| last.as_ref().is_none_or(|l| !Arc::ptr_eq(l, f))) {
            if let Some(fitted) = fit(&f) {
                slot.show(fitted);
            }
            last = Some(f);
        }
        due = (due + period).max(Instant::now());
        std::thread::sleep(due - Instant::now().min(due));
    }
}

/// アプリの音と NDI の音声。カメラと Spout2 には音がない
#[cfg(windows)]
fn listen(kind: Kind, entry: Entry, slot: &Slot) {
    use rarvs_livein::audio::{Feed, LiveInput};
    let input = match kind {
        Kind::Window => LiveInput::Process(rarvs_livein::wgc::window_pid(entry.handle)),
        Kind::Ndi => LiveInput::Ndi(entry.name),
        Kind::Camera | Kind::Spout => return,
    };
    let mut feed = match Feed::open(input) {
        Ok(f) => f,
        Err(why) => return eprintln!("{why}"),
    };
    let mut buf = Vec::new();
    while !slot.stopped() {
        buf.clear();
        if let Err(why) = feed.read(&mut buf) {
            return eprintln!("{why}");
        }
        let mut q = slot.sound.lock().unwrap();
        q.extend(&buf);
        // 誰も引き取らないときにも、増え続けないようにする
        let extra = q.len().saturating_sub(SOUND_MAX * 4);
        q.drain(..extra);
    }
}

fn watch_camera(name: &str, slot: &Slot) {
    // 直前まで開いていたカメラは、放されるまで少し待つ
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(600));
        }
        if slot.stopped() || read_camera(name, slot) {
            break;
        }
    }
    if !slot.stopped() {
        slot.end();
    }
}

/// カメラを読み続ける。1 枚でも映ったら true
fn read_camera(name: &str, slot: &Slot) -> bool {
    let mut cmd = background(tool("ffmpeg"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "dshow", "-rtbufsize", "64M", "-fflags", "nobuffer", "-flags", "low_delay"])
        .args(["-i", &format!("video={name}")])
        .args(["-an", "-vf", &fit_filter(), "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let Ok(mut child) = cmd.spawn() else { return false };
    let Some(mut out) = child.stdout.take() else { return false };
    *slot.camera.lock().unwrap() = Some(child);
    let mut seen = false;
    // 登録する前に捨てられていたら、`Feed` は止められていない
    while !slot.stopped() {
        let mut data = vec![0u8; WIDTH * HEIGHT * 3];
        if out.read_exact(&mut data).is_err() {
            break;
        }
        if let Some(f) = RgbFrame::from_raw(WIDTH, HEIGHT, data) {
            slot.show(f);
            seen = true;
        }
    }
    if let Some(mut c) = slot.camera.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    seen
}

/// 縮小・拡大の重み: 出力の画素ごとの (入力の始まり, 重み)。縮めるときは覆う範囲を平均し、広げるときは直線でつなぐ
fn taps(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    let reach = step.max(1.0);
    (0..to)
        .map(|i| {
            let center = (i as f32 + 0.5) * step - 0.5;
            let first = (center - reach).ceil().max(0.0) as usize;
            let last = ((center + reach).floor() as usize).min(from - 1);
            let mut w: Vec<f32> = (first..=last).map(|x| (1.0 - (x as f32 - center).abs() / reach).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            w.iter_mut().for_each(|v| *v /= sum);
            (first, w)
        })
        .collect()
}

/// 4:3 の画面 (画素は正方でない) に、縦横比を保って収める
fn fit(f: &RawFrame) -> Option<RgbFrame> {
    let (w, h) = (f.width as usize, f.height as usize);
    if w == 0 || h == 0 || f.data.len() < w * h * 4 {
        return None;
    }
    let shape = f.dar.unwrap_or(w as f32 / h as f32) * 3.0 / 4.0;
    let tw = ((WIDTH as f32 * shape.min(1.0)).round() as usize).clamp(1, WIDTH);
    let th = ((HEIGHT as f32 / shape.max(1.0)).round() as usize).clamp(1, HEIGHT);
    let [r, g, b] = if f.pix_fmt == "bgra" { [2, 1, 0] } else { [0, 1, 2] };
    let (across, down) = (taps(w, tw), taps(h, th));
    // 先に横、次に縦
    let mut rows = vec![0.0f32; tw * 3 * h];
    rows.par_chunks_exact_mut(tw * 3).zip(f.data.par_chunks_exact(w * 4)).for_each(|(dst, src)| {
        for (d, (first, weights)) in dst.chunks_exact_mut(3).zip(&across) {
            for (p, k) in src[first * 4..].chunks_exact(4).zip(weights) {
                d[0] += p[r] as f32 * k;
                d[1] += p[g] as f32 * k;
                d[2] += p[b] as f32 * k;
            }
        }
    });
    let mut out = RgbFrame::new(WIDTH, HEIGHT);
    let (left, top) = ((WIDTH - tw) / 2, (HEIGHT - th) / 2);
    let lines = out.data.par_chunks_exact_mut(WIDTH * 3).skip(top).zip(&down);
    lines.for_each(|(dst, (first, weights))| {
        let mut sum = vec![0.0f32; tw * 3];
        for (row, k) in rows[first * tw * 3..].chunks_exact(tw * 3).zip(weights) {
            sum.iter_mut().zip(row).for_each(|(s, v)| *s += v * k);
        }
        dst[left * 3..].iter_mut().zip(&sum).for_each(|(d, s)| *d = (s + 0.5) as u8);
    });
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(width: u32, height: u32, pix_fmt: &'static str, dar: Option<f32>, pixel: [u8; 4]) -> RawFrame {
        RawFrame { width, height, pix_fmt, dar, data: pixel.repeat((width * height) as usize) }
    }

    fn at(f: &RgbFrame, x: usize, y: usize) -> [u8; 3] {
        f.data[(y * WIDTH + x) * 3..][..3].try_into().unwrap()
    }

    #[test]
    fn wide_pictures_get_bars() {
        let f = fit(&raw(1920, 1080, "bgra", None, [50, 100, 200, 255])).unwrap();
        // 16:9 は 480 × 3/4 = 360 行になる
        assert_eq!([59, 60, 419, 420].map(|y| at(&f, 377, y)), [[0; 3], [200, 100, 50], [200, 100, 50], [0; 3]]);
        assert_eq!((at(&f, 0, 240), at(&f, 753, 240)), ([200, 100, 50], [200, 100, 50]));
        // 縦長は左右が空く
        let f = fit(&raw(300, 600, "rgba", None, [200, 100, 50, 255])).unwrap();
        assert_eq!((at(&f, 100, 240), at(&f, 377, 0), at(&f, 653, 240)), ([0; 3], [200, 100, 50], [0; 3]));
        // 送り手が 4:3 と言えば、画素の数によらず画面いっぱい
        let f = fit(&raw(754, 480, "rgba", Some(4.0 / 3.0), [9, 9, 9, 255])).unwrap();
        assert!(f.data.iter().all(|v| *v == 9));
        assert!(fit(&raw(0, 10, "rgba", None, [0; 4])).is_none());
    }

    #[test]
    fn shrinking_averages_fine_stripes() {
        let mut f = raw(3016, 1920, "rgba", Some(4.0 / 3.0), [0; 4]);
        f.data.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % 2 == 0).for_each(|(_, p)| p.fill(255));
        let f = fit(&f).unwrap();
        assert!(at(&f, 377, 240).iter().all(|v| v.abs_diff(128) <= 2), "{:?}", at(&f, 377, 240));
    }

    #[test]
    fn reads_camera_names() {
        let log = "[in#0 @ 01] \"USB カメラ\" (video)\r\n[in#0 @ 01]   Alternative name \"@device_pnp\"\r\n[in#0 @ 01] \"Mic\" (audio)\r\n";
        assert_eq!(camera_names(log), ["USB カメラ"]);
    }

    #[test]
    fn sound_waits_until_enough_arrives() {
        let mut feed = Feed { slot: Arc::default(), primed: false };
        let push = |f: &Feed, n: usize| f.slot.sound.lock().unwrap().extend(vec![0.5f32; n * 2]);
        let mut out = vec![0.0f32; 1600];
        push(&feed, 1000);
        feed.sound(&mut out);
        assert_eq!(out[0], 0.0);
        push(&feed, 1400);
        feed.sound(&mut out);
        assert_eq!((out[0], out[1599]), (0.5, 0.5));
        push(&feed, 20_000);
        feed.sound(&mut out);
        assert_eq!(feed.slot.sound.lock().unwrap().len(), PRIME * 2 - 1600, "溜まりすぎたら詰める");
    }
}
