//! macOS のカメラ (AVFoundation) とウィンドウキャプチャ (ScreenCaptureKit)。
//!
//! 取り込んだフレームは [`crate::livein`] がフィールド周波数で読み出す。
//! どちらも「プライバシーとセキュリティ」の許可が要るので、無ければ許可を求めて理由をエラーで返す。

use crate::livein::{LiveSource, RawFrame};
use crate::winlist::WindowInfo;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaType, AVMediaTypeVideo,
};
use objc2_core_foundation::{CFDictionary, CGRect};
use objc2_core_graphics::{
    CGMainDisplayID, CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation,
    CGRequestScreenCaptureAccess, CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSMutableDictionary, NSNumber, NSObjectProtocol, NSString,
};
use objc2_screen_capture_kit::{
    SCContentFilter, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate,
    SCStreamFrameInfoContentRect, SCStreamFrameInfoContentScale, SCStreamFrameInfoScaleFactor,
    SCStreamOutput, SCStreamOutputType, SCWindow,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Latest = Arc<Mutex<Option<Arc<RawFrame>>>>;

/// 画素の並びが BGRA のバッファから `rect` = (x, y, 幅, 高さ) を写す (None なら全体)
fn copy_pixels(buf: &CVPixelBuffer, rect: Option<(usize, usize, usize, usize)>) -> Option<RawFrame> {
    if CVPixelBufferGetPixelFormatType(buf) != kCVPixelFormatType_32BGRA {
        return None;
    }
    let (bw, bh) = (CVPixelBufferGetWidth(buf), CVPixelBufferGetHeight(buf));
    let (x, y, w, h) = rect.unwrap_or((0, 0, bw, bh));
    let (x, y) = (x.min(bw), y.min(bh));
    let (w, h) = (w.min(bw - x), h.min(bh - y));
    if w == 0 || h == 0 {
        return None;
    }
    let flags = CVPixelBufferLockFlags::ReadOnly;
    if unsafe { CVPixelBufferLockBaseAddress(buf, flags) } != 0 {
        return None;
    }
    let base = CVPixelBufferGetBaseAddress(buf) as *const u8;
    let pitch = CVPixelBufferGetBytesPerRow(buf);
    let mut data = Vec::with_capacity(w * h * 4);
    if !base.is_null() {
        for r in y..y + h {
            // SAFETY: ロック中のバッファの、上で範囲に収めた行の中だけを読む
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(base.add(r * pitch + x * 4), w * 4)
            });
        }
    }
    unsafe { CVPixelBufferUnlockBaseAddress(buf, flags) };
    (!data.is_empty()).then_some(RawFrame {
        width: w as u32,
        height: h as u32,
        pix_fmt: "bgra",
        dar: None,
        data,
    })
}

fn describe(e: &NSError) -> String {
    e.localizedDescription().to_string()
}

// ---------------------------------------------------------------- カメラ

fn video_type() -> &'static AVMediaType {
    unsafe { AVMediaTypeVideo }.expect("AVMediaTypeVideo")
}

/// カメラと一覧に出す名前。同じ名前のものは 2 台目から番号を付ける
fn cameras() -> Vec<(String, Retained<AVCaptureDevice>)> {
    // 後継の AVCaptureDeviceDiscoverySession は、外付けを指す種類の名前が OS の版で違う。こちらは全部を返す
    #[allow(deprecated)]
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(video_type()) };
    let names = devices.iter().map(|d| unsafe { d.localizedName() }.to_string()).collect();
    unique_names(names).into_iter().zip(devices.iter()).collect()
}

fn unique_names(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let mut unique = name.clone();
        let mut n = 2;
        while out.contains(&unique) {
            unique = format!("{name} ({n})");
            n += 1;
        }
        out.push(unique);
    }
    out
}

pub fn list_cameras() -> Vec<String> {
    cameras().into_iter().map(|c| c.0).collect()
}

/// カメラの許可を確かめる。まだ聞いていなければ聞いて、答えを待つ
/// (処理スレッドを止めないように、エンジンに渡す前に呼ぶ)
pub fn request_camera_access() -> Result<(), String> {
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(video_type()) };
    let ok = match status {
        AVAuthorizationStatus::Authorized => true,
        AVAuthorizationStatus::NotDetermined => {
            let (tx, rx) = channel();
            let done = RcBlock::new(move |ok: Bool| {
                let _ = tx.send(ok.as_bool());
            });
            unsafe {
                AVCaptureDevice::requestAccessForMediaType_completionHandler(video_type(), &done)
            };
            rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false)
        }
        _ => false,
    };
    ok.then_some(()).ok_or_else(|| {
        "カメラの使用が許可されていません。「システム設定 > プライバシーとセキュリティ > カメラ」で許可してください".into()
    })
}

struct CameraIvars {
    latest: Latest,
}

define_class!(
    // SAFETY: NSObject を継承するだけで、Drop も持たない
    #[unsafe(super(NSObject))]
    #[ivars = CameraIvars]
    struct CameraDelegate;

    unsafe impl NSObjectProtocol for CameraDelegate {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for CameraDelegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn did_output(&self, _: &AVCaptureOutput, sample: &CMSampleBuffer, _: &AVCaptureConnection) {
            if let Some(f) = unsafe { sample.image_buffer() }.and_then(|b| copy_pixels(&b, None)) {
                *self.ivars().latest.lock().unwrap() = Some(Arc::new(f));
            }
        }
    }
);

/// カメラの取り込み。最新のフレームを `latest` に置き続ける
pub struct Camera {
    device: Retained<AVCaptureDevice>,
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureVideoDataOutput>,
    _delegate: Retained<CameraDelegate>,
    latest: Latest,
}

// SAFETY: どのスレッドから呼んでもよいオブジェクトで、作ったあとは 1 つのスレッドからしか触らない
unsafe impl Send for Camera {}

impl Camera {
    /// `size` を指定すると、その大きさに変換させて受け取る
    pub fn open(name: &str, size: Option<(u32, u32)>) -> Result<Self, String> {
        // 許可は呼び出し側で求めてある
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(video_type()) };
        if status != AVAuthorizationStatus::Authorized {
            return Err("カメラの使用が許可されていません".into());
        }
        let device = cameras()
            .into_iter()
            .find(|c| c.0 == name)
            .ok_or_else(|| format!("カメラ「{name}」が見つかりません"))?
            .1;
        let fail = |why: &str| format!("カメラ「{name}」を開けません: {why}");
        let latest = Latest::default();
        unsafe {
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|e| fail(&describe(&e)))?;
            let session = AVCaptureSession::new();
            if !session.canAddInput(&input) {
                return Err(fail("入力を追加できません"));
            }
            session.addInput(&input);

            let output = AVCaptureVideoDataOutput::new();
            let settings = NSMutableDictionary::<NSString, AnyObject>::new();
            let set = |key: &objc2_core_foundation::CFString, v: u32| {
                // CFString と NSString は同じもの (toll-free bridged)
                let key = &*(key as *const _ as *const NSString);
                let v = NSNumber::new_u32(v);
                let _: () = msg_send![&settings, setObject: &*v, forKey: key];
            };
            set(kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA);
            if let Some((w, h)) = size {
                set(kCVPixelBufferWidthKey, w);
                set(kCVPixelBufferHeightKey, h);
            }
            output.setVideoSettings(Some(&settings));
            output.setAlwaysDiscardsLateVideoFrames(true);
            let delegate: Retained<CameraDelegate> = {
                let this = CameraDelegate::alloc().set_ivars(CameraIvars { latest: latest.clone() });
                msg_send![super(this), init]
            };
            let queue = DispatchQueue::new("dev.rarvs.camera", None);
            output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*delegate)), Some(&queue));
            if !session.canAddOutput(&output) {
                return Err(fail("出力を追加できません"));
            }
            session.addOutput(&output);
            session.startRunning();
            if !session.isRunning() {
                return Err(fail("取り込みを始められません"));
            }
            Ok(Self { device, session, output, _delegate: delegate, latest })
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        unsafe {
            self.output.setSampleBufferDelegate_queue(None, None);
            self.session.stopRunning();
        }
    }
}

impl LiveSource for Camera {
    fn latest(&mut self) -> Option<Arc<RawFrame>> {
        self.latest.lock().unwrap().clone()
    }

    fn closed(&self) -> bool {
        // 抜かれた
        !unsafe { self.device.isConnected() }
    }
}

// ---------------------------------------------------------------- ウィンドウ

fn check_screen_access() -> Result<(), String> {
    // 初回は OS の確認画面が出る。許可が効くのはアプリを起動し直してから
    if CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() {
        return Ok(());
    }
    Err("画面収録が許可されていません。「システム設定 > プライバシーとセキュリティ > 画面収録」で許可してから、アプリを起動し直してください".into())
}

/// ふつうのウィンドウ (手前にあるものから)。`on_screen` = false なら別のデスクトップにあるものも含む
fn shareable_windows(on_screen: bool) -> Result<Vec<Retained<SCWindow>>, String> {
    check_screen_access()?;
    // ウィンドウサーバーへの接続を済ませておく (GUI のないプロセスでは ScreenCaptureKit が異常終了する)
    CGMainDisplayID();
    let (tx, rx) = channel();
    let done = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let r = match unsafe { content.as_ref() } {
            Some(c) => Ok(SendArray(unsafe { c.windows() })),
            None => Err(unsafe { error.as_ref() }.map_or_else(String::new, describe)),
        };
        let _ = tx.send(r);
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, on_screen, &done,
        )
    };
    let windows = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "応答がありません".to_string())
        .and_then(|r| r)
        .map_err(|e| format!("ウィンドウの一覧を取得できません: {e}"))?;
    let own = std::process::id() as i32;
    Ok(windows
        .0
        .iter()
        .filter(|w| unsafe {
            // 0 以外はメニューバーや Dock など
            w.windowLayer() == 0 && w.owningApplication().is_some_and(|a| a.processID() != own)
        })
        .collect())
}

struct SendArray(Retained<NSArray<SCWindow>>);
// SAFETY: 変更されない配列と、値を読むだけのオブジェクト
unsafe impl Send for SendArray {}

/// 一覧に出す名前。題名だけでは何のウィンドウか分からないことが多いので、アプリ名も付ける
fn window_label(w: &SCWindow) -> Option<String> {
    let title = unsafe { w.title() }.map(|t| t.to_string()).unwrap_or_default();
    let app = unsafe { w.owningApplication() }
        .map(|a| unsafe { a.applicationName() }.to_string())
        .unwrap_or_default();
    join_label(title.trim(), app.trim())
}

fn join_label(title: &str, app: &str) -> Option<String> {
    match (title, app) {
        ("", "") => None,
        ("", s) | (s, "") => Some(s.into()),
        (t, a) if t == a => Some(t.into()),
        (t, a) => Some(format!("{t} — {a}")),
    }
}

/// 1 ポイントあたりの画素数
fn filter_scale(filter: &SCContentFilter) -> f64 {
    // macOS 14 から
    if filter.respondsToSelector(sel!(pointPixelScale)) {
        unsafe { filter.pointPixelScale() as f64 }
    } else {
        // 分かるまでの仮の値。最初のフレームの情報で直す
        1.0
    }
}

fn window_filter(w: &SCWindow) -> Retained<SCContentFilter> {
    unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), w) }
}

pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
    Ok(shareable_windows(true)?
        .iter()
        .filter_map(|w| {
            let size = unsafe { w.frame() }.size;
            // 見えない補助ウィンドウを除く
            if size.width < 40.0 || size.height < 40.0 {
                return None;
            }
            let scale = filter_scale(&window_filter(w));
            Some(WindowInfo {
                title: window_label(w)?,
                hwnd: unsafe { w.windowID() } as u64,
                width: (size.width * scale).round() as i32,
                height: (size.height * scale).round() as i32,
            })
        })
        .collect())
}

/// 一覧から選んだ ID のウィンドウ。もう無ければ (開き直しなど) 名前が一致するもの
fn find_window(title: &str, id: Option<u64>) -> Result<Retained<SCWindow>, String> {
    let windows = shareable_windows(false)?;
    windows
        .iter()
        .find(|w| id == Some(unsafe { w.windowID() } as u64))
        .or_else(|| windows.iter().find(|w| window_label(w).as_deref() == Some(title)))
        .cloned()
        .ok_or_else(|| format!("ウィンドウ「{title}」が見つかりません"))
}

fn stream_config((w, h): (usize, usize)) -> Retained<SCStreamConfiguration> {
    unsafe {
        let c = SCStreamConfiguration::new();
        c.setWidth(w);
        c.setHeight(h);
        c.setPixelFormat(kCVPixelFormatType_32BGRA);
        c.setMinimumFrameInterval(CMTime::new(1, 60));
        c.setShowsCursor(true);
        // macOS 14 から
        if c.respondsToSelector(sel!(setIgnoreShadowsSingleWindow:)) {
            c.setIgnoreShadowsSingleWindow(true);
        }
        c
    }
}

/// フレームに付いてくる、絵の入っている範囲の情報
#[derive(Clone, Copy, Debug)]
struct Content {
    /// 絵の入っている範囲 [ポイント]
    rect: CGRect,
    /// ウィンドウからの縮小率
    scale: f64,
    /// 1 ポイントあたりの画素数
    factor: f64,
}

impl Content {
    fn of(sample: &CMSampleBuffer) -> Option<Self> {
        unsafe {
            let list = sample.sample_attachments_array(false)?;
            // CFArray / CFDictionary は NSArray / NSDictionary と同じもの (toll-free bridged)
            let list = &*(&*list as *const _ as *const NSArray<NSDictionary<NSString, AnyObject>>);
            let info = list.firstObject()?;
            let num = |key| {
                info.objectForKey(key)
                    .and_then(|v| v.downcast::<NSNumber>().ok())
                    .map(|v| v.doubleValue())
            };
            let dict = info.objectForKey(SCStreamFrameInfoContentRect)?;
            let mut rect = CGRect::default();
            if !CGRectMakeWithDictionaryRepresentation(
                Some(&*(&*dict as *const AnyObject as *const CFDictionary)),
                &mut rect,
            ) {
                return None;
            }
            let c = Self {
                rect,
                scale: num(SCStreamFrameInfoContentScale)?,
                factor: num(SCStreamFrameInfoScaleFactor)?,
            };
            (c.scale > 0.0 && c.factor > 0.0).then_some(c)
        }
    }

    /// 絵の入っている範囲 (x, y, 幅, 高さ) [画素]
    fn pixels(&self) -> (usize, usize, usize, usize) {
        let p = |v: f64| (v * self.factor).round().max(0.0) as usize;
        let r = &self.rect;
        (p(r.origin.x), p(r.origin.y), p(r.size.width), p(r.size.height))
    }

    /// 縮小せずに取り込むのに要る大きさ [画素]
    fn native(&self) -> (usize, usize) {
        let p = |v: f64| (v / self.scale * self.factor).round().max(2.0) as usize;
        (p(self.rect.size.width), p(self.rect.size.height))
    }
}

struct WindowIvars {
    latest: Latest,
    closed: Arc<AtomicBool>,
    /// 頼んである大きさ [画素]
    size: Mutex<(usize, usize)>,
}

define_class!(
    // SAFETY: NSObject を継承するだけで、Drop も持たない
    #[unsafe(super(NSObject))]
    #[ivars = WindowIvars]
    struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl SCStreamDelegate for WindowDelegate {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn did_stop(&self, _: &SCStream, error: &NSError) {
            crate::debuglog::push("window", &describe(error));
            self.ivars().closed.store(true, Ordering::Relaxed);
        }
    }

    unsafe impl SCStreamOutput for WindowDelegate {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn did_output(&self, stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            // 絵が変わっていないときは画素の無い通知だけが来る
            let Some(buf) = (unsafe { sample.image_buffer() }) else {
                return;
            };
            let content = Content::of(sample);
            if let Some(c) = &content {
                // ウィンドウの大きさ (や画面の倍率) が変わった: 次のフレームから新しい大きさで受け取る
                let mut size = self.ivars().size.lock().unwrap();
                let native = c.native();
                if native.0.abs_diff(size.0) > 1 || native.1.abs_diff(size.1) > 1 {
                    *size = native;
                    unsafe { stream.updateConfiguration_completionHandler(&stream_config(native), None) };
                }
            }
            if let Some(f) = copy_pixels(&buf, content.map(|c| c.pixels())) {
                *self.ivars().latest.lock().unwrap() = Some(Arc::new(f));
            }
        }
    }
);

/// ウィンドウの取り込み。最新のフレームを `latest` に置き続ける
pub struct WindowCapture {
    id: u32,
    stream: Retained<SCStream>,
    _delegate: Retained<WindowDelegate>,
    latest: Latest,
    closed: Arc<AtomicBool>,
    checked: Mutex<Instant>,
}

// SAFETY: どのスレッドから呼んでもよいオブジェクトで、作ったあとは 1 つのスレッドからしか触らない
unsafe impl Send for WindowCapture {}

impl WindowCapture {
    pub fn open(title: &str, id: Option<u64>) -> Result<Self, String> {
        let window = find_window(title, id)?;
        let fail = |why: String| format!("ウィンドウをキャプチャできません: {why}");
        let latest = Latest::default();
        let closed = Arc::new(AtomicBool::new(false));
        unsafe {
            let filter = window_filter(&window);
            let scale = filter_scale(&filter);
            let frame = window.frame().size;
            let size = (
                (frame.width * scale).round().max(2.0) as usize,
                (frame.height * scale).round().max(2.0) as usize,
            );
            let delegate: Retained<WindowDelegate> = {
                let this = WindowDelegate::alloc().set_ivars(WindowIvars {
                    latest: latest.clone(),
                    closed: closed.clone(),
                    size: Mutex::new(size),
                });
                msg_send![super(this), init]
            };
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &stream_config(size),
                Some(ProtocolObject::from_ref(&*delegate)),
            );
            let queue = DispatchQueue::new("dev.rarvs.window", None);
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*delegate),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|e| fail(describe(&e)))?;
            let (tx, rx) = channel();
            let started = RcBlock::new(move |e: *mut NSError| {
                let _ = tx.send(e.as_ref().map(describe));
            });
            stream.startCaptureWithCompletionHandler(Some(&started));
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(None) => {}
                Ok(Some(e)) => return Err(fail(e)),
                Err(_) => return Err(fail("応答がありません".into())),
            }
            Ok(Self {
                id: window.windowID(),
                stream,
                _delegate: delegate,
                latest,
                closed,
                checked: Mutex::new(Instant::now()),
            })
        }
    }
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        let (tx, rx) = channel();
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = tx.send(());
        });
        unsafe { self.stream.stopCaptureWithCompletionHandler(Some(&done)) };
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}

impl LiveSource for WindowCapture {
    fn latest(&mut self) -> Option<Arc<RawFrame>> {
        self.latest.lock().unwrap().clone()
    }

    fn closed(&self) -> bool {
        // ウィンドウが閉じても通知が来ないことがあるので、まだあるかをときどき見る
        let mut checked = self.checked.lock().unwrap();
        if checked.elapsed() > Duration::from_secs(1) {
            *checked = Instant::now();
            let list = CGWindowListCopyWindowInfo(CGWindowListOption::OptionIncludingWindow, self.id);
            if list.is_some_and(|l| l.count() == 0) {
                self.closed.store(true, Ordering::Relaxed);
            }
        }
        self.closed.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffmpeg::{FrameStream, ScalingMethod, StreamFrame, StreamSpec, VideoFormat};

    #[test]
    fn same_camera_names_get_numbers() {
        let names = ["A", "B", "A", "A"].map(String::from).to_vec();
        assert_eq!(unique_names(names), ["A", "B", "A (2)", "A (3)"]);
    }

    #[test]
    fn window_labels() {
        assert_eq!(join_label("", ""), None);
        assert_eq!(join_label("", "Finder").as_deref(), Some("Finder"));
        assert_eq!(join_label("Finder", "Finder").as_deref(), Some("Finder"));
        assert_eq!(join_label("書類", "Finder").as_deref(), Some("書類 — Finder"));
    }

    /// 2 秒読んで、枚数と平均の明るさを確かめる
    fn check(spec: &StreamSpec) {
        let tv = rarvs_ntsc::Params::default().tv();
        let mut s = FrameStream::open(spec, false, VideoFormat::of(tv)).unwrap();
        s.wait_first().unwrap();
        let t = Instant::now();
        let (mut n, mut last) = (0, None);
        while t.elapsed() < Duration::from_secs(2) {
            if let Ok(f) = s.recv_timeout(Duration::from_millis(500)).map(StreamFrame::into_rgb) {
                n += 1;
                last = Some(f);
            }
        }
        let f = last.unwrap();
        let mean = f.data.iter().map(|&b| b as u64).sum::<u64>() / f.data.len() as u64;
        println!("{n} frames in 2 s, {}x{}, mean {mean}", f.width, f.height);
        if let Ok(out) = std::env::var("VHS_TEST_OUT") {
            image::RgbImage::from_raw(f.width as u32, f.height as u32, f.data).unwrap().save(out).unwrap();
        }
        assert!(n > 100, "{n}");
        assert!(mean > 2, "真っ黒");
    }

    /// カメラと許可が必要: `cargo test -p rarvs-gui maccap::tests::camera -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn camera_stream() {
        request_camera_access().unwrap();
        let list = list_cameras();
        println!("{list:?}");
        check(&StreamSpec::Camera {
            device: list[0].clone(),
            width: None,
            height: None,
            fps: None,
            scaling: ScalingMethod::Area,
            fit: Default::default(),
        });
    }

    /// 画面収録の許可が必要。`VHS_TEST_WINDOW` を含む名前のウィンドウ (なければ先頭) を取り込む:
    /// `cargo test -p rarvs-gui maccap::tests::window_stream -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn window_stream() {
        let list = list_windows().unwrap();
        for w in &list {
            println!("{} {}x{} {}", w.hwnd, w.width, w.height, w.title);
        }
        let want = std::env::var("VHS_TEST_WINDOW").unwrap_or_default();
        let w = list.iter().find(|w| w.title.contains(&want)).expect("ウィンドウがない");
        let mut cap = WindowCapture::open(&w.title, Some(w.hwnd)).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let f = cap.latest().expect("絵が出てこない");
        println!("取り込み {}x{}", f.width, f.height);
        assert!((f.width as i32 - w.width).abs() <= 2 && (f.height as i32 - w.height).abs() <= 2);
        assert!(!cap.closed());
        drop(cap);
        check(&StreamSpec::Window {
            title: w.title.clone(),
            hwnd: Some(w.hwnd),
            capture_audio: false,
            monitor_audio: false,
            crop_x: 0,
            crop_y: 0,
            crop_width: 0,
            crop_height: 0,
            scaling: ScalingMethod::Area,
            fit: Default::default(),
        });
    }
}
