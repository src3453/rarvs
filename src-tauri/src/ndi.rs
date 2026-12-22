//! NDI の送受信。
//!
//! NDI のランタイムは再配布に条件があるので同梱せず、利用者が入れたものを実行時に読み込む。
//! 構造体は NDI SDK のヘッダ (Processing.NDI.structs.h など、MIT ライセンス) に合わせている。

use crate::ffmpeg::AUDIO_RATE;
use crate::livein::{LiveSource, RawFrame};
use crate::outputs::{Sink, VideoInfo};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Instance = *mut c_void;

const FRAME_NONE: i32 = 0;
const FRAME_VIDEO: i32 = 1;
const FRAME_AUDIO: i32 = 2;
const FRAME_ERROR: i32 = 4;
const PROGRESSIVE: i32 = 1;
const TIMECODE_SYNTHESIZE: i64 = i64::MAX;
const COLOR_RGBX_RGBA: i32 = 2;
const BANDWIDTH_AUDIO_ONLY: i32 = 10;
const BANDWIDTH_HIGHEST: i32 = 100;
const RGBA: u32 = u32::from_le_bytes(*b"RGBA");
const RGBX: u32 = u32::from_le_bytes(*b"RGBX");

#[repr(C)]
#[derive(Clone, Copy)]
struct Source {
    name: *const c_char,
    url: *const c_char,
}

#[repr(C)]
struct FindCreate {
    show_local_sources: bool,
    groups: *const c_char,
    extra_ips: *const c_char,
}

#[repr(C)]
struct RecvCreate {
    source: Source,
    color_format: i32,
    bandwidth: i32,
    allow_video_fields: bool,
    name: *const c_char,
}

#[repr(C)]
struct SendCreate {
    name: *const c_char,
    groups: *const c_char,
    clock_video: bool,
    clock_audio: bool,
}

#[repr(C)]
struct VideoFrame {
    xres: i32,
    yres: i32,
    fourcc: u32,
    rate_n: i32,
    rate_d: i32,
    /// 0 なら正方画素
    aspect: f32,
    format: i32,
    timecode: i64,
    data: *mut u8,
    stride: i32,
    metadata: *const c_char,
    timestamp: i64,
}

#[repr(C)]
struct AudioFrame {
    rate: i32,
    channels: i32,
    samples: i32,
    timecode: i64,
    /// チャンネルごとに並ぶ f32
    data: *mut f32,
    channel_stride: i32,
    metadata: *const c_char,
    timestamp: i64,
}

macro_rules! ndi_api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            _lib: Library,
        }

        impl Api {
            unsafe fn bind(lib: Library) -> Result<Self, libloading::Error> {
                unsafe {
                    Ok(Self {
                        $($field: *lib.get(concat!($symbol, "\0").as_bytes())?,)*
                        _lib: lib,
                    })
                }
            }
        }
    };
}

ndi_api! {
    initialize = "NDIlib_initialize": fn() -> bool;
    find_create = "NDIlib_find_create_v2": fn(*const FindCreate) -> Instance;
    find_wait = "NDIlib_find_wait_for_sources": fn(Instance, u32) -> bool;
    find_sources = "NDIlib_find_get_current_sources": fn(Instance, *mut u32) -> *const Source;
    recv_create = "NDIlib_recv_create_v3": fn(*const RecvCreate) -> Instance;
    recv_destroy = "NDIlib_recv_destroy": fn(Instance);
    recv_capture = "NDIlib_recv_capture_v2": fn(Instance, *mut VideoFrame, *mut AudioFrame, *mut c_void, u32) -> i32;
    recv_free_video = "NDIlib_recv_free_video_v2": fn(Instance, *const VideoFrame);
    recv_free_audio = "NDIlib_recv_free_audio_v2": fn(Instance, *const AudioFrame);
    send_create = "NDIlib_send_create": fn(*const SendCreate) -> Instance;
    send_destroy = "NDIlib_send_destroy": fn(Instance);
    send_video = "NDIlib_send_send_video_v2": fn(Instance, *const VideoFrame);
    send_audio = "NDIlib_send_send_audio_v2": fn(Instance, *const AudioFrame);
}

/// ランタイムを探す場所 (前にあるものを優先)
fn candidates() -> Vec<PathBuf> {
    let file = if cfg!(windows) {
        "Processing.NDI.Lib.x64.dll"
    } else if cfg!(target_os = "macos") {
        "libndi.dylib"
    } else {
        "libndi.so"
    };
    let files: Vec<String> = if cfg!(target_os = "linux") {
        vec![format!("{file}.6"), format!("{file}.5"), file.into()]
    } else {
        vec![file.into()]
    };
    let mut out: Vec<PathBuf> = std::env::var_os("RARVS_NDI_LIB").map(PathBuf::from).into_iter().collect();
    let mut dirs: Vec<PathBuf> = ["NDI_RUNTIME_DIR_V6", "NDI_RUNTIME_DIR_V5"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    // 起動したあとに入れたランタイムは環境変数にまだ出ないので、既定の場所も見る
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            dirs.push(p.join("NDI/NDI 6 Runtime/v6"));
            dirs.push(p.join("NDI/NDI 5 Runtime/v5"));
        }
    } else {
        dirs.push("/usr/local/lib".into());
        dirs.push("/usr/lib".into());
        dirs.push("/usr/lib/x86_64-linux-gnu".into());
    }
    for d in dirs {
        out.extend(files.iter().map(|f| d.join(f)));
    }
    out.retain(|p| p.is_absolute() && p.is_file());
    out
}

/// 読み込んだランタイム。見つからなければ、あとで入れたときのために次もまた探す
fn api() -> Result<&'static Api, String> {
    static API: Mutex<Option<&'static Api>> = Mutex::new(None);
    let mut slot = API.lock().unwrap();
    if let Some(a) = *slot {
        return Ok(a);
    }
    let mut last = None;
    for path in candidates() {
        let r = unsafe { Library::new(&path).and_then(|l| Api::bind(l)) };
        match r {
            Ok(a) if unsafe { (a.initialize)() } => {
                crate::debuglog::push("ndi", &format!("ランタイム: {}", path.display()));
                let a: &'static Api = Box::leak(Box::new(a));
                *slot = Some(a);
                return Ok(a);
            }
            Ok(_) => last = Some("この CPU では NDI を使えません".to_string()),
            Err(e) => last = Some(format!("NDI ランタイムを読み込めません ({}): {e}", path.display())),
        }
    }
    Err(last.unwrap_or_else(|| "NDI ランタイムが見つかりません".into()))
}

/// ネットワーク上のソースを探し続けるもの。見つかるまで時間がかかるので、一度作ったら残す
struct Finder {
    api: &'static Api,
    inst: Instance,
    since: Instant,
}

// インスタンスは FINDER の Mutex 越しにしか触らない
unsafe impl Send for Finder {}

static FINDER: Mutex<Option<Finder>> = Mutex::new(None);

impl Finder {
    /// (名前, アドレス) の一覧
    fn sources(&self) -> Vec<(CString, Option<CString>)> {
        let mut n = 0u32;
        unsafe {
            let p = (self.api.find_sources)(self.inst, &mut n);
            if p.is_null() {
                return Vec::new();
            }
            std::slice::from_raw_parts(p, n as usize)
                .iter()
                .filter(|s| !s.name.is_null())
                .map(|s| {
                    let url = (!s.url.is_null()).then(|| CStr::from_ptr(s.url).to_owned());
                    (CStr::from_ptr(s.name).to_owned(), url)
                })
                .collect()
        }
    }
}

fn with_finder<R>(f: impl FnOnce(&Finder) -> R) -> Result<R, String> {
    let api = api()?;
    let mut slot = FINDER.lock().unwrap();
    if slot.is_none() {
        let create = FindCreate {
            show_local_sources: true,
            groups: null(),
            extra_ips: null(),
        };
        let inst = unsafe { (api.find_create)(&create) };
        if inst.is_null() {
            return Err("NDI のソースを探せません".into());
        }
        *slot = Some(Finder {
            api,
            inst,
            since: Instant::now(),
        });
    }
    Ok(f(slot.as_ref().unwrap()))
}

/// 見つかっている NDI ソースの名前。探し始めてから 2 秒は、出そろうのを待つ
pub fn list_sources() -> Result<Vec<String>, String> {
    with_finder(|f| {
        const SETTLE: Duration = Duration::from_secs(2);
        while let Some(left) = SETTLE.checked_sub(f.since.elapsed()) {
            // 変化があると早く戻るので、残り時間まで繰り返す
            unsafe { (f.api.find_wait)(f.inst, left.as_millis().max(1) as u32) };
        }
        let mut names: Vec<String> = f
            .sources()
            .into_iter()
            .map(|(n, _)| n.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    })
}

struct Receiver {
    api: &'static Api,
    inst: Instance,
}

// 受信のインスタンスはどのスレッドからも使える (同時には触らない)
unsafe impl Send for Receiver {}

impl Receiver {
    fn open(name: &str, bandwidth: i32) -> Result<Self, String> {
        let api = api()?;
        let cname = CString::new(name).map_err(|_| "NDI ソースの名前が正しくありません")?;
        // アドレスが分かっていれば渡す (なければランタイムが名前で探す)
        let url = with_finder(|f| f.sources())?
            .into_iter()
            .find(|(n, _)| *n == cname)
            .and_then(|(_, u)| u);
        let create = RecvCreate {
            source: Source {
                name: cname.as_ptr(),
                url: url.as_ref().map_or(null(), |u| u.as_ptr()),
            },
            color_format: COLOR_RGBX_RGBA,
            bandwidth,
            allow_video_fields: false,
            name: c"RARVS".as_ptr(),
        };
        let inst = unsafe { (api.recv_create)(&create) };
        if inst.is_null() {
            return Err(format!("NDI ソース「{name}」に接続できません"));
        }
        Ok(Self { api, inst })
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        unsafe { (self.api.recv_destroy)(self.inst) };
    }
}

/// NDI の映像の受信。ソースが消えているあいだは最後のフレームを出し続け、戻れば自動でつながる
pub struct VideoReceiver {
    recv: Receiver,
    last: Option<Arc<RawFrame>>,
}

impl VideoReceiver {
    pub fn open(name: &str) -> Result<Self, String> {
        Ok(Self {
            recv: Receiver::open(name, BANDWIDTH_HIGHEST)?,
            last: None,
        })
    }
}

/// 受け取ったフレームを詰めて写す。扱えない形式なら None
fn copy_video(v: &VideoFrame) -> Option<RawFrame> {
    if v.data.is_null() || v.xres <= 0 || v.yres <= 0 || !matches!(v.fourcc, RGBA | RGBX) {
        return None;
    }
    let (w, h, row) = (v.xres as usize, v.yres as usize, v.xres as usize * 4);
    let stride = usize::try_from(v.stride).ok().filter(|&s| s >= row)?;
    let src = unsafe { std::slice::from_raw_parts(v.data, stride * (h - 1) + row) };
    let mut data = Vec::with_capacity(row * h);
    for line in src.chunks(stride) {
        data.extend_from_slice(&line[..row]);
    }
    let square = w as f32 / h as f32;
    Some(RawFrame {
        width: w as u32,
        height: h as u32,
        pix_fmt: "rgba",
        dar: (v.aspect > 0.0 && (v.aspect / square - 1.0).abs() > 0.005).then_some(v.aspect),
        data,
    })
}

impl LiveSource for VideoReceiver {
    fn latest(&mut self) -> Option<Arc<RawFrame>> {
        let (api, inst) = (self.recv.api, self.recv.inst);
        // 溜まっているフレームを最後まで読み、いちばん新しいものだけを写す
        let mut newest: Option<VideoFrame> = None;
        for _ in 0..16 {
            let mut v: VideoFrame = unsafe { std::mem::zeroed() };
            let kind = unsafe { (api.recv_capture)(inst, &mut v, null_mut(), null_mut(), 0) };
            if kind == FRAME_VIDEO {
                if let Some(old) = newest.replace(v) {
                    unsafe { (api.recv_free_video)(inst, &old) };
                }
            } else if matches!(kind, FRAME_NONE | FRAME_ERROR) {
                break;
            }
        }
        if let Some(v) = newest {
            if let Some(f) = copy_video(&v) {
                self.last = Some(Arc::new(f));
            }
            unsafe { (api.recv_free_video)(inst, &v) };
        }
        self.last.clone()
    }
}

/// 線形補間で 48 kHz にする (NDI はほぼ 48 kHz なので、44.1 kHz などのとき用)
#[derive(Default)]
struct Resampler {
    prev: [f32; 2],
    /// 次に出すサンプルの位置 (`prev` が 0、届いた先頭が 1)
    pos: f64,
}

impl Resampler {
    fn process(&mut self, input: &[[f32; 2]], rate: u32, out: &mut Vec<f32>) {
        if rate == AUDIO_RATE {
            out.extend(input.iter().flatten());
            return;
        }
        let step = rate as f64 / AUDIO_RATE as f64;
        while self.pos < input.len() as f64 {
            let i = self.pos as usize;
            let t = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.prev } else { input[i - 1] };
            let b = input[i];
            out.extend([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            self.pos += step;
        }
        self.pos -= input.len() as f64;
        if let Some(l) = input.last() {
            self.prev = *l;
        }
    }
}

/// NDI の音声だけの受信 (映像は [`VideoReceiver`] が別につなぐ)
#[cfg_attr(not(windows), allow(dead_code))]
pub struct AudioReceiver {
    recv: Receiver,
    resampler: Resampler,
    frames: Vec<[f32; 2]>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl AudioReceiver {
    pub fn open(name: &str) -> Result<Self, String> {
        Ok(Self {
            recv: Receiver::open(name, BANDWIDTH_AUDIO_ONLY)?,
            resampler: Resampler::default(),
            frames: Vec::new(),
        })
    }

    /// 届いた音声を `out` に足す (48 kHz ステレオ、インターリーブ)。最大 `wait_ms` 待つ
    pub fn read(&mut self, out: &mut Vec<f32>, wait_ms: u32) {
        let (api, inst) = (self.recv.api, self.recv.inst);
        let deadline = Instant::now() + Duration::from_millis(wait_ms as u64);
        let mut wait = wait_ms;
        for _ in 0..64 {
            let mut a: AudioFrame = unsafe { std::mem::zeroed() };
            let kind = unsafe { (api.recv_capture)(inst, null_mut(), &mut a, null_mut(), wait) };
            match kind {
                FRAME_AUDIO => {
                    self.push(&a, out);
                    unsafe { (api.recv_free_audio)(inst, &a) };
                    wait = 0;
                }
                FRAME_NONE => return,
                FRAME_ERROR => {
                    // 切断中はすぐ戻ってくるので、空回りしないように待つ
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    return;
                }
                _ => wait = 0,
            }
        }
    }

    fn push(&mut self, a: &AudioFrame, out: &mut Vec<f32>) {
        if a.data.is_null() || a.samples <= 0 || a.channels <= 0 || a.rate <= 0 {
            return;
        }
        let n = a.samples as usize;
        let channel = |c: usize| unsafe {
            let p = (a.data as *const u8).add(c * a.channel_stride as usize) as *const f32;
            std::slice::from_raw_parts(p, n)
        };
        let left = channel(0);
        let right = if a.channels > 1 { channel(1) } else { left };
        self.frames.clear();
        self.frames.extend(left.iter().zip(right).map(|(&l, &r)| [l, r]));
        self.resampler.process(&self.frames, a.rate as u32, out);
    }
}

/// NDI の送信
pub struct Sender {
    api: &'static Api,
    inst: Instance,
    planar: Vec<f32>,
}

impl Sender {
    pub fn create(name: &str) -> Result<Self, String> {
        let api = api()?;
        let cname = CString::new(name).map_err(|_| "NDI の名前が正しくありません")?;
        // 送る間隔はエンジンが作るので、ランタイムには待たせない
        let create = SendCreate {
            name: cname.as_ptr(),
            groups: null(),
            clock_video: false,
            clock_audio: false,
        };
        let inst = unsafe { (api.send_create)(&create) };
        if inst.is_null() {
            return Err(format!("NDI「{name}」を作れません (同じ名前が使われていないか確かめてください)"));
        }
        Ok(Self {
            api,
            inst,
            planar: Vec::new(),
        })
    }
}

impl Sink for Sender {
    fn video(&mut self, v: &VideoInfo, rgba: &[u8]) -> Result<(), String> {
        let frame = VideoFrame {
            xres: v.width as i32,
            yres: v.height as i32,
            fourcc: RGBX,
            rate_n: v.rate.0 as i32,
            rate_d: v.rate.1 as i32,
            aspect: v.aspect.0 as f32 / v.aspect.1 as f32,
            format: PROGRESSIVE,
            timecode: TIMECODE_SYNTHESIZE,
            // 送信では書き換えられない
            data: rgba.as_ptr() as *mut u8,
            stride: v.width as i32 * 4,
            metadata: null(),
            timestamp: 0,
        };
        unsafe { (self.api.send_video)(self.inst, &frame) };
        Ok(())
    }

    fn audio(&mut self, stereo: &[f32]) {
        let n = stereo.len() / 2;
        if n == 0 {
            return;
        }
        self.planar.clear();
        self.planar.extend(stereo.iter().step_by(2).take(n));
        self.planar.extend(stereo.iter().skip(1).step_by(2).take(n));
        let frame = AudioFrame {
            rate: AUDIO_RATE as i32,
            channels: 2,
            samples: n as i32,
            timecode: TIMECODE_SYNTHESIZE,
            data: self.planar.as_mut_ptr(),
            channel_stride: (n * 4) as i32,
            metadata: null(),
            timestamp: 0,
        };
        unsafe { (self.api.send_audio)(self.inst, &frame) };
    }

    fn repeats(&self) -> bool {
        true
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        unsafe { (self.api.send_destroy)(self.inst) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layout_matches_sdk() {
        // 64 bit の C の配置 (ポインタと i64 は 8 バイト境界)
        assert_eq!(std::mem::size_of::<VideoFrame>(), 72);
        assert_eq!(std::mem::offset_of!(VideoFrame, timecode), 32);
        assert_eq!(std::mem::offset_of!(VideoFrame, metadata), 56);
        assert_eq!(std::mem::size_of::<AudioFrame>(), 56);
        assert_eq!(std::mem::size_of::<RecvCreate>(), 40);
        assert_eq!(std::mem::size_of::<SendCreate>(), 24);
    }

    /// 44.1 kHz を細切れに渡しても、つなぎ目で途切れない
    #[test]
    fn resampler_is_continuous_across_blocks() {
        let mut r = Resampler::default();
        let mut out = Vec::new();
        let sine: Vec<[f32; 2]> = (0..44100)
            .map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / 44100.0).sin(); 2])
            .collect();
        for c in sine.chunks(441) {
            r.process(c, 44100, &mut out);
        }
        assert!((out.len() / 2).abs_diff(48000) <= 1, "{}", out.len() / 2);
        let step = 440.0 * std::f32::consts::TAU / 48000.0;
        let jump = out.chunks(2).zip(out.chunks(2).skip(1)).map(|(a, b)| (b[0] - a[0]).abs());
        assert!(jump.fold(0.0, f32::max) < step * 1.05);
    }

    /// ランタイムが必要: `cargo test -p rarvs-gui ndi -- --ignored --nocapture`
    /// (既定の場所になければ `RARVS_NDI_LIB` で指定)
    #[test]
    #[ignore]
    fn sends_and_receives() {
        let name = format!("RARVS test {}", std::process::id());
        let mut tx = Sender::create(&name).unwrap();
        let t = Instant::now();
        let full = loop {
            if let Some(n) = list_sources().unwrap().into_iter().find(|n| n.contains(&name)) {
                break n;
            }
            assert!(t.elapsed() < Duration::from_secs(15), "ソースが見つからない");
            std::thread::sleep(Duration::from_millis(100));
        };
        println!("{full} ({:?})", t.elapsed());
        let mut video = VideoReceiver::open(&full).unwrap();
        let mut audio = AudioReceiver::open(&full).unwrap();
        let info = VideoInfo { width: 754, height: 480, aspect: (4, 3), rate: (60000, 1001) };
        let rgba = [200u8, 100, 50, 255].repeat(754 * 480);
        let (mut heard, mut got, mut phase) = (Vec::new(), None, 0u32);
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            tx.video(&info, &rgba).unwrap();
            let block: Vec<f32> = (0..800)
                .flat_map(|i| {
                    let s = ((phase + i) as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin();
                    [s * 0.5, s * 0.25]
                })
                .collect();
            phase += 800;
            tx.audio(&block);
            audio.read(&mut heard, 0);
            got = video.latest().or(got);
            std::thread::sleep(Duration::from_millis(16));
        }
        let f = got.expect("映像が届かない");
        println!("{}x{} dar {:?} {:?}, 音声 {} サンプル", f.width, f.height, f.dar, &f.data[..4], heard.len() / 2);
        assert_eq!((f.width, f.height), (754, 480));
        assert!((f.dar.unwrap() - 4.0 / 3.0).abs() < 0.01);
        for (a, b) in f.data[..3].iter().zip([200u8, 100, 50]) {
            assert!(a.abs_diff(b) <= 3);
        }
        assert!(heard.len() / 2 > 48000, "{}", heard.len());
        let peak = |c: usize| heard.iter().skip(c).step_by(2).fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak(0) - 0.5).abs() < 0.02 && (peak(1) - 0.25).abs() < 0.02, "{} {}", peak(0), peak(1));
    }
}
