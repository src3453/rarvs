//! ライブ入力の音声を取り込む: ウィンドウのアプリ (WASAPI のプロセスループバック、Windows 10 2004 以降) と NDI。
//!
//! 取り込んだ音声はテープの音声処理に通し、既定の出力デバイスで鳴らす (モニター) と同時に、
//! 録画中なら一時 WAV に書く。録画の終わりに映像と多重化する。

use crate::engine::Shared;
use crate::ffmpeg::{AUDIO_RATE, open_file_audio, write_wav_header};
use std::collections::VecDeque;
use std::io::{BufWriter, Read, Seek, Write};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use rarvs_fx::audio::AudioProcessor;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface, implement};

/// 48 kHz / 2ch / f32
fn format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: 2,
        nSamplesPerSec: AUDIO_RATE,
        nAvgBytesPerSec: AUDIO_RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// 録画中の音声 (一時 WAV)
pub struct WavSink {
    out: BufWriter<std::fs::File>,
    written: u64,
    /// 音声処理の遅れを打ち消すため頭で捨てるサンプル数 (インターリーブ)
    skip: usize,
    pub path: PathBuf,
}

impl WavSink {
    pub fn create(path: PathBuf) -> Result<Self, String> {
        let file =
            std::fs::File::create(&path).map_err(|e| format!("一時ファイルを作れません: {e}"))?;
        let mut out = BufWriter::new(file);
        write_wav_header(&mut out, 0).map_err(|e| e.to_string())?;
        Ok(Self {
            out,
            written: 0,
            skip: usize::MAX,
            path,
        })
    }

    fn write(&mut self, s: &[f32], latency: usize) {
        if self.skip == usize::MAX {
            self.skip = latency * 2;
        }
        let n = self.skip.min(s.len());
        self.skip -= n;
        for v in &s[n..] {
            let _ = self.out.write_all(&v.to_le_bytes());
        }
        self.written += (s.len() - n) as u64;
    }

    /// ヘッダを書き直して閉じる。1 サンプルもなければ None
    pub fn finish(self) -> Result<Option<PathBuf>, String> {
        let mut file = self.out.into_inner().map_err(|e| e.to_string())?;
        if self.written == 0 {
            drop(file);
            let _ = std::fs::remove_file(&self.path);
            return Ok(None);
        }
        file.seek(std::io::SeekFrom::Start(0))
            .map_err(|e| e.to_string())?;
        write_wav_header(&mut file, self.written * 4).map_err(|e| e.to_string())?;
        Ok(Some(self.path))
    }
}

/// ライブ音声の取り込み元
pub enum LiveInput {
    /// プロセス (と子プロセス)
    Process(u32),
    /// NDI のソース名
    Ndi(String),
}

/// ライブ音声の取り込み。捨てると止まる
pub struct LiveAudio {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Some のあいだ処理した音声を書き込む (録画)
    pub sink: Arc<Mutex<Option<WavSink>>>,
}

impl LiveAudio {
    pub fn start(input: LiveInput, monitor: bool, shared: Arc<Shared>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let sink: Arc<Mutex<Option<WavSink>>> = Arc::new(Mutex::new(None));
        let (rtx, rrx) = channel();
        let (s2, k2) = (stop.clone(), sink.clone());
        let thread = std::thread::Builder::new()
            .name("vhs-audio".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                run(input, monitor, &shared, &s2, &k2, rtx);
                unsafe { CoUninitialize() };
            })
            .map_err(|e| e.to_string())?;
        match rrx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(thread),
                sink,
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("音声スレッドが止まりました".into()),
        }
    }
}

impl Drop for LiveAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// 動画ファイルの音声。ffmpeg に `start` 秒から実時間で読ませ、テープの音声処理を通して
/// 既定の出力デバイスで鳴らすと同時に、録画中なら一時 WAV に書く。捨てると止まる
///
/// 一時停止とシークでは**出力デバイスを開いたまま**にして、ffmpeg の読み出しだけを止める。
/// 一時停止のたびにデバイスを開き直すと、ドライバによっては開き直しに失敗して
/// 無音のまま戻らなくなるため (失敗は画面にも出ない)。
pub struct FileAudio {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    /// 音を出さず無音を流し続ける (特殊再生)。録音も無音で続く
    muted: Arc<AtomicBool>,
    /// 再開・シークする位置 [秒]。読み取ったら消す
    request: Arc<Mutex<Option<f64>>>,
    thread: Option<JoinHandle<()>>,
    /// Some のあいだ処理した音声を書き込む (録画)
    pub sink: Arc<Mutex<Option<WavSink>>>,
}

impl FileAudio {
    pub fn start(
        path: PathBuf,
        start: f64,
        looped: bool,
        monitor: bool,
        shared: Arc<Shared>,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let request: Arc<Mutex<Option<f64>>> = Arc::new(Mutex::new(None));
        let sink: Arc<Mutex<Option<WavSink>>> = Arc::new(Mutex::new(None));
        let (rtx, rrx) = channel();
        let (s2, k2, p2, r2) = (stop.clone(), sink.clone(), paused.clone(), request.clone());
        let m2 = muted.clone();
        let thread = std::thread::Builder::new()
            .name("vhs-file-audio".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                run_file(&path, start, looped, monitor, &shared, &s2, &p2, &m2, &r2, &k2, rtx);
                unsafe { CoUninitialize() };
            })
            .map_err(|e| e.to_string())?;
        match rrx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                paused,
                muted,
                request,
                thread: Some(thread),
                sink,
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("音声スレッドが止まりました".into()),
        }
    }

    /// 音声スレッドがまだ動いている (デコードが先に終わっていない)
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// 一時停止する (出力デバイスは開いたまま。音は止まる)
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// `at` 秒から再開する。一時停止を解く前に位置を渡すので、再開位置を取り違えない
    pub fn resume(&self, at: f64) {
        *self.request.lock().unwrap() = Some(at);
        self.muted.store(false, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
    }

    /// 音声を切る (デッキの早送り・巻き戻し・スチルと同じ)。一時停止と違い、無音のまま流れ続ける。
    /// 戻すときは [`Self::seek`] で位置を渡してから解く
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
        if muted {
            self.paused.store(false, Ordering::Relaxed);
        }
    }

    /// `at` 秒へシークする (再生中でも出力デバイスは開き直さない)
    pub fn seek(&self, at: f64) {
        *self.request.lock().unwrap() = Some(at);
    }
}

impl Drop for FileAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(Mutex<Sender<()>>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _op: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.lock().unwrap().send(());
        Ok(())
    }
}

/// プロセスループバックの IAudioClient を作る
fn activate_loopback(pid: u32) -> Result<IAudioClient, String> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // BLOB は params を指すだけなので PropVariantClear させない (ManuallyDrop)
    let pv = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: &params as *const _ as *mut u8,
                    },
                },
            }),
        },
    });
    let (tx, rx) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(Mutex::new(tx)).into();
    let op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*pv as *const PROPVARIANT),
            &handler,
        )
    }
    .map_err(|e| format!("音声の取り込みを開始できません (Windows 10 2004 以降が必要です): {e}"))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| "音声の取り込みの開始が完了しません".to_string())?;
    let mut hr = HRESULT(0);
    let mut unk: Option<IUnknown> = None;
    unsafe { op.GetActivateResult(&mut hr, &mut unk) }.map_err(|e| e.to_string())?;
    hr.ok()
        .map_err(|e| format!("音声の取り込みを開始できません: {e}"))?;
    unk.ok_or("音声の取り込みを開始できません")?
        .cast()
        .map_err(|e| e.to_string())
}

struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

fn open_capture(pid: u32) -> Result<Capture, String> {
    let client = activate_loopback(pid)?;
    let wfx = format();
    let e = |e: windows::core::Error| format!("音声の取り込みを開始できません: {e}");
    unsafe {
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                2_000_000, // 200 ms
                0,
                &wfx,
                None,
            )
            .map_err(e)?;
        let event = CreateEventW(None, false, false, None).map_err(e)?;
        client.SetEventHandle(event).map_err(e)?;
        let capture: IAudioCaptureClient = client.GetService().map_err(e)?;
        client.Start().map_err(e)?;
        Ok(Capture {
            client,
            capture,
            event,
        })
    }
}

impl Capture {
    /// 届いた音声を `buf` に足す (48 kHz ステレオ、インターリーブ)。最大 20 ms 待つ
    fn read(&mut self, buf: &mut Vec<f32>) -> Result<(), String> {
        unsafe { WaitForSingleObject(self.event, 20) };
        loop {
            let n = unsafe { self.capture.GetNextPacketSize() }
                .map_err(|e| format!("音声の取り込みが止まりました: {e}"))?;
            if n == 0 {
                return Ok(());
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
            }
            .is_err()
            {
                return Ok(());
            }
            let len = frames as usize * 2;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                buf.resize(buf.len() + len, 0.0);
            } else {
                let s = unsafe { std::slice::from_raw_parts(data as *const f32, len) };
                buf.extend_from_slice(s);
            }
            unsafe {
                let _ = self.capture.ReleaseBuffer(frames);
            }
        }
    }
}

enum Feed {
    Process(Capture),
    Ndi(crate::ndi::AudioReceiver),
}

impl Feed {
    fn open(input: LiveInput) -> Result<Self, String> {
        match input {
            LiveInput::Process(pid) => open_capture(pid).map(Self::Process),
            LiveInput::Ndi(name) => crate::ndi::AudioReceiver::open(&name).map(Self::Ndi),
        }
    }

    fn read(&mut self, buf: &mut Vec<f32>) -> Result<(), String> {
        match self {
            Self::Process(c) => c.read(buf),
            Self::Ndi(r) => {
                r.read(buf, 20);
                Ok(())
            }
        }
    }
}

struct Render {
    client: IAudioClient,
    render: IAudioRenderClient,
    frames: u32,
}

impl Drop for Render {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// 既定の出力デバイス
fn open_render() -> windows::core::Result<Render> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let wfx = format();
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            1_000_000, // 100 ms
            0,
            &wfx,
            None,
        )?;
        let render: IAudioRenderClient = client.GetService()?;
        let frames = client.GetBufferSize()?;
        client.Start()?;
        Ok(Render {
            client,
            render,
            frames,
        })
    }
}

impl Render {
    /// 鳴らせるだけ `queue` (インターリーブ) から書き込む
    fn feed(&self, queue: &mut VecDeque<f32>) -> windows::core::Result<()> {
        let n = self.space()?.min((queue.len() / 2) as u32);
        if n == 0 {
            return Ok(());
        }
        unsafe {
            let p = self.render.GetBuffer(n)? as *mut f32;
            let dst = std::slice::from_raw_parts_mut(p, n as usize * 2);
            for (d, s) in dst.iter_mut().zip(queue.drain(..n as usize * 2)) {
                *d = s;
            }
            self.render.ReleaseBuffer(n, 0)
        }
    }

    /// あと何フレーム書き込めるか
    fn space(&self) -> windows::core::Result<u32> {
        unsafe { Ok(self.frames.saturating_sub(self.client.GetCurrentPadding()?)) }
    }

    /// `src` (インターリーブ) をそのまま書き込む
    fn write(&self, src: &[f32]) -> windows::core::Result<()> {
        let n = (src.len() / 2) as u32;
        if n == 0 {
            return Ok(());
        }
        unsafe {
            let p = self.render.GetBuffer(n)? as *mut f32;
            std::ptr::copy_nonoverlapping(src.as_ptr(), p, src.len());
            self.render.ReleaseBuffer(n, 0)
        }
    }
}

/// モニターの出力デバイスを開く。失敗したら数回やり直し、理由を画面に出す
/// (黙って諦めると、そのあと無音のまま戻らなくなる)
fn open_monitor(shared: &Shared) -> Option<Render> {
    let mut last = String::new();
    for attempt in 0..3 {
        match open_render() {
            Ok(r) => return Some(r),
            Err(e) => {
                last = e.to_string();
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    shared.stats.lock().unwrap().error = Some(format!("モニターの出力デバイスを開けません: {last}"));
    None
}

fn run(
    input: LiveInput,
    monitor: bool,
    shared: &Shared,
    stop: &AtomicBool,
    sink: &Mutex<Option<WavSink>>,
    ready: Sender<Result<(), String>>,
) {
    let mut feed = match Feed::open(input) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let render = if monitor { open_monitor(shared) } else { None };
    let _ = ready.send(Ok(()));

    let levels = shared.audio_levels.feed();
    let rate = AUDIO_RATE as usize;
    let mut seen = 0u64;
    let mut proc: Option<AudioProcessor> = None;
    let mut latency = 0usize;
    let mut queue: VecDeque<f32> = VecDeque::new();
    let mut buf: Vec<f32> = Vec::new();
    let start = Instant::now();
    let mut produced = 0usize; // フレーム
    let mut primed = false;

    while !stop.load(Ordering::Relaxed) {
        buf.clear();
        if let Err(e) = feed.read(&mut buf) {
            shared.stats.lock().unwrap().error = Some(e);
            return;
        }

        // パラメータが変わったら作り直す
        let v = shared.params_version();
        if v != seen {
            seen = v;
            let p = shared.params.lock().unwrap().clone();
            proc = p.audio.enabled.then(|| AudioProcessor::new(&p.audio, &p.audio_env(), AUDIO_RATE));
            latency = proc.as_ref().map_or(0, AudioProcessor::latency);
        }

        // 対象のアプリが鳴っていないとパケットが来ないことがある。
        // 録画の音声が映像より短くならないよう、時計に対して 100 ms 以上遅れたら無音で埋める
        let expected = (start.elapsed().as_secs_f64() * rate as f64) as usize;
        let have = produced + buf.len() / 2;
        if expected > have + rate / 10 {
            buf.resize(buf.len() + (expected - have - rate / 20) * 2, 0.0);
        }
        if buf.is_empty() {
            continue;
        }
        produced += buf.len() / 2;

        if let Some(p) = &mut proc {
            p.process(&mut buf);
        }
        levels.push(&buf);
        shared.outputs.push_audio(&buf, Duration::ZERO);
        if let Some(s) = sink.lock().unwrap().as_mut() {
            s.write(&buf, latency);
        }
        if let Some(r) = &render {
            // モニター音量は鳴らすときだけ掛ける (録画の音声は処理したままのレベル)
            let gain = shared.monitor_volume();
            queue.extend(buf.iter().map(|v| v * gain));
            // 遅れが溜まったら捨てて詰める (取り込みと出力の時計のずれ)
            let max = rate / 5 * 2;
            if queue.len() > max {
                let drop_n = queue.len() - rate / 20 * 2;
                queue.drain(..drop_n);
            }
            // 最初は少し溜めてから鳴らす (途切れ防止)
            if !primed && queue.len() < rate / 50 * 2 {
                continue;
            }
            primed = true;
            let _ = r.feed(&mut queue);
        }
    }
}

/// ffmpeg の音声の読み出し 1 本。再開・シークでは同じ出力デバイスのまま読み直す
struct AudioChild {
    child: std::process::Child,
    out: std::process::ChildStdout,
    stderr: Arc<Mutex<String>>,
    stderr_reader: Option<JoinHandle<()>>,
}

impl AudioChild {
    fn open(path: &Path, start: f64, looped: bool) -> Result<Self, String> {
        let mut child = open_file_audio(path, start, looped)?;
        let out = child.stdout.take().unwrap();
        let stderr = Arc::new(Mutex::new(String::new()));
        let stderr_reader = child
            .stderr
            .take()
            .map(|e| crate::ffmpeg::drain_stderr(e, stderr.clone()));
        Ok(Self {
            child,
            out,
            stderr,
            stderr_reader,
        })
    }

    /// 読み出しを止める (最後まで読めていれば待つだけ)
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // 標準エラーの読み手は待たない: 同時に起動した別の ffmpeg が書き込み側のハンドルを引き継いでいると
        // 終わらず、ここで音声スレッドが固まって、シークしても音が戻らなくなる
        self.stderr_reader.take();
    }
}

/// 動画ファイルの音声を 10 ms ずつデコードし、処理して鳴らす。
/// ffmpeg は実時間で止めず、出力へ渡す分だけ先まで読ませる (実時間の刻みは出力デバイスが作る)。
/// 読むのを止めると ffmpeg がパイプで詰まるので、捨てるときは止める (kill する)
///
/// 一時停止とシークでは出力デバイスを開いたまま ffmpeg だけを読み直す。
/// 一時停止のたびにデバイスを開き直すと、ドライバによっては開き直しに失敗して無音のまま戻らない。
fn run_file(
    path: &Path,
    start: f64,
    looped: bool,
    monitor: bool,
    shared: &Shared,
    stop: &AtomicBool,
    paused: &AtomicBool,
    muted: &AtomicBool,
    request: &Mutex<Option<f64>>,
    sink: &Mutex<Option<WavSink>>,
    ready: Sender<Result<(), String>>,
) {
    let levels = shared.audio_levels.feed();
    let render = if monitor { open_monitor(shared) } else { None };
    let mut cur = match AudioChild::open(path, start, looped) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));

    let rate = AUDIO_RATE as usize;
    const CHUNK: usize = 480; // 10 ms
    // 出力デバイスのバッファは 100 ms。これを切らさないよう、常に 100〜200 ms 先まで
    // デコードしておく。デコードは実時間より速いので、パイプが詰まると ffmpeg が止まる
    const PRIME: usize = 4800 * 2; // 100 ms (インターリーブ)
    const HIGH: usize = 9600 * 2; // 200 ms
    let mut bytes = vec![0u8; CHUNK * 8];
    let mut samples = vec![0f32; CHUNK * 2];
    let mut out = vec![0f32; HIGH + CHUNK * 2];
    let mut seen = 0u64;
    let mut proc: Option<AudioProcessor> = None;
    let mut latency = 0usize;
    let mut queue: VecDeque<f32> = VecDeque::with_capacity(HIGH + CHUNK * 2);
    let mut primed = false;
    let mut frames_read = 0u64;
    // 出力へ渡したフレーム数 (モニターが無いときは実時間の時計に合わせる)
    let mut played = 0usize;
    let mut clock = Instant::now();
    let mut eof = false;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // パラメータが変わったら作り直す (一時停止中でも反映する)
        let v = shared.params_version();
        if v != seen {
            seen = v;
            let p = shared.params.lock().unwrap().clone();
            proc = p.audio.enabled.then(|| AudioProcessor::new(&p.audio, &p.audio_env(), AUDIO_RATE));
            latency = proc.as_ref().map_or(0, AudioProcessor::latency);
        }

        // ---- 一時停止: 出力デバイスは開いたまま音を出さない。溜めた音は捨てる ----
        // ffmpeg はパイプが詰まって自然に止まる (止めたことを検出する必要はない)
        if paused.load(Ordering::Relaxed) {
            queue.clear();
            primed = false;
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }

        // ---- 再開・シーク: 指定の位置から ffmpeg を読み直す ----
        let want = request.lock().unwrap().take();
        if let Some(at) = want {
            cur.stop();
            match AudioChild::open(path, at, looped) {
                Ok(c) => cur = c,
                Err(e) => {
                    shared.stats.lock().unwrap().error = Some(format!("音声を開き直せません: {e}"));
                    break;
                }
            }
            queue.clear();
            primed = false;
            eof = false;
            frames_read = 0;
            played = 0;
            clock = Instant::now();
            let p = shared.params.lock().unwrap().clone();
            proc = p.audio.enabled.then(|| AudioProcessor::new(&p.audio, &p.audio_env(), AUDIO_RATE));
            latency = proc.as_ref().map_or(0, AudioProcessor::latency);
            seen = shared.params_version();
        }

        // ---- 特殊再生: 無音を流す。読み出しはパイプが詰まって待つので、戻るときすぐ鳴らせる ----
        if muted.load(Ordering::Relaxed) {
            queue.clear();
            let space = match &render {
                Some(r) => r.space().unwrap_or(0) as usize,
                None => ((clock.elapsed().as_secs_f64() * rate as f64) as usize).saturating_sub(played),
            };
            let n = space.min(out.len() / 2);
            if n > 0 {
                let out = &mut out[..n * 2];
                out.fill(0.0);
                played += n;
                if let Some(s) = sink.lock().unwrap().as_mut() {
                    s.write(out, latency);
                }
                if let Some(r) = &render {
                    let _ = r.write(out);
                }
            }
            primed = true;
            std::thread::sleep(Duration::from_millis(3));
            continue;
        }

        // ---- 出力へ渡す ----
        let space = if let Some(r) = &render {
            // 最初は少し溜めてから鳴らす (デバイスのバッファを切らさない)
            if primed || eof || queue.len() >= PRIME {
                primed = true;
                r.space().unwrap_or(0) as usize
            } else {
                0
            }
        } else {
            // 出力デバイスが無い (録画だけ) ときは実時間で消費する
            let due = (clock.elapsed().as_secs_f64() * rate as f64) as usize;
            due.saturating_sub(played)
        };
        let n = space.min(queue.len() / 2);
        if n > 0 {
            let out = &mut out[..n * 2];
            for v in out.iter_mut() {
                *v = queue.pop_front().unwrap();
            }
            played += n;
            levels.push(out);
            // 出力デバイスで鳴るのは、いま溜まっている分のあと。送信もその時刻に合わせる
            let ahead = render.as_ref().map_or(0, |r| (r.frames as usize).saturating_sub(space));
            shared.outputs.push_audio(out, Duration::from_secs_f64(ahead as f64 / rate as f64));
            if let Some(s) = sink.lock().unwrap().as_mut() {
                s.write(out, latency);
            }
            if let Some(r) = &render {
                // モニター音量は鳴らすときだけ掛ける (録画の音声は処理したままのレベル)
                let gain = shared.monitor_volume();
                for v in out.iter_mut() {
                    *v *= gain;
                }
                let _ = r.write(out);
            }
        }
        // 最後まで渡したら、出力デバイスが鳴り終えるのを待って抜ける
        if eof
            && queue.is_empty()
            && render
                .as_ref()
                .is_none_or(|r| r.space().is_ok_and(|s| s == r.frames))
        {
            break;
        }

        // ---- デコード ----
        if eof || queue.len() >= HIGH {
            // 出力が空くのを待つ (ffmpeg はパイプ詰まりで止まる)
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        // 端数が出ないよう、読めた分だけ処理する
        let mut filled = 0;
        while filled < bytes.len() {
            match cur.out.read(&mut bytes[filled..]) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => filled += n,
                Err(_) => {
                    eof = true;
                    break;
                }
            }
        }
        let frames = filled / 8;
        if frames == 0 {
            continue;
        }
        frames_read += frames as u64;
        let buf = &mut samples[..frames * 2];
        for (i, v) in buf.iter_mut().enumerate() {
            *v = f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        }
        if let Some(p) = &mut proc {
            p.process(buf);
        }
        queue.extend(buf.iter().copied());
    }
    let stopped = stop.load(Ordering::Relaxed);
    if stopped {
        cur.stop();
    }
    let status = cur.child.wait();
    if stopped {
        cur.stderr_reader.take();
    } else if let Some(t) = cur.stderr_reader.take() {
        let _ = t.join();
    }
    // 自分で止めた場合を除き、途中でデコードが失敗したら理由を画面に出す
    if frames_read > 0 && !stopped && !status.map(|s| s.success()).unwrap_or(false) {
        let tail = cur.stderr.lock().unwrap().trim().to_string();
        if !tail.is_empty() {
            shared.stats.lock().unwrap().error = Some(format!("音声のデコードが終了しました: {tail}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 音を出しているプロセスが必要 (VHS_TEST_RAW=1 で音声処理を切る): `VHS_TEST_PID=1234 cargo test -p rarvs-gui procaudio -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn captures_process_audio() {
        let pid: u32 = std::env::var("VHS_TEST_PID")
            .expect("VHS_TEST_PID")
            .parse()
            .unwrap();
        let engine = crate::engine::Engine::start();
        if std::env::var_os("VHS_TEST_RAW").is_some() {
            let mut p = rarvs_ntsc::Params::default();
            p.audio.enabled = false;
            engine.set_params(p);
        }
        let a = LiveAudio::start(LiveInput::Process(pid), false, engine.shared.clone()).unwrap();
        let path = std::env::temp_dir().join("vhs_test_live.wav");
        *a.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_secs(3));
        let sink = a.sink.lock().unwrap().take().unwrap();
        drop(a);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let secs = samples.len() as f32 / 2.0 / AUDIO_RATE as f32;
        let peak = samples.iter().fold(0f32, |m, v| m.max(v.abs()));
        println!("{secs:.2} s, peak {peak:.3}, {}", p.display());
        assert!((secs - 3.0).abs() < 0.3, "{secs}");
    }

    /// 動画ファイルの音声をモニター再生したとき、出力が途切れない (無音の穴ができない)。
    /// 自分のプロセスの音声をプロセスループバックで録り、波形の途中に長い無音が無いことを見る。
    /// ffmpeg と既定の出力デバイスが必要:
    /// `cargo test -p rarvs-gui file_audio_monitor -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_audio_monitor_does_not_drop_out() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("vhs_test_monitor_src_{}.wav", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=3",
                "-ac",
                "2",
                "-ar",
                "48000",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = crate::engine::Engine::start();
        // 処理の遅れを挟まず、途切れだけを見る
        let mut p = rarvs_ntsc::Params::default();
        p.audio.enabled = false;
        engine.set_params(p);

        let a = FileAudio::start(src.clone(), 0.0, false, true, engine.shared.clone()).unwrap();
        // 再生が始まってから自分のプロセスの出力を録る
        let cap = LiveAudio::start(LiveInput::Process(std::process::id()), false, engine.shared.clone()).unwrap();
        let path = dir.join(format!("vhs_test_monitor_cap_{}.wav", std::process::id()));
        *cap.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_secs(4));
        let sink = cap.sink.lock().unwrap().take().unwrap();
        drop(cap);
        drop(a);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let frames = samples.len() / 2;
        // サイン波の振幅は 1/8。無音はこれより十分小さい
        let loud = |i: usize| samples[i * 2].abs() > 1e-3 || samples[i * 2 + 1].abs() > 1e-3;
        let first = (0..frames).find(|&i| loud(i)).expect("音声が録れていません");
        let last = (0..frames).rev().find(|&i| loud(i)).unwrap();
        let mut gap = 0;
        let mut max_gap = 0;
        for i in first..=last {
            if loud(i) {
                gap = 0;
            } else {
                gap += 1;
                max_gap = max_gap.max(gap);
            }
        }
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&p);
        println!(
            "captured {:.2} s, max silent run {:.1} ms",
            frames as f32 / AUDIO_RATE as f32,
            max_gap as f32 * 1000.0 / AUDIO_RATE as f32
        );
        // 30 ms 以上の穴はアンダーフローとして聞こえる
        assert!(
            max_gap < AUDIO_RATE as usize * 30 / 1000,
            "出力が {:.1} ms 途切れました",
            max_gap as f32 * 1000.0 / AUDIO_RATE as f32
        );
    }

    /// 動画ファイルの音声を 48 kHz ステレオにデコードし、テープの音声処理を通して
    /// WAV に書ける。ffmpeg が必要:
    /// `cargo test -p rarvs-gui processes_file_audio -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn processes_file_audio() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("vhs_test_file_audio_{}.wav", std::process::id()));
        // 2 秒のサイン波 (振幅 1/8)
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-ac",
                "2",
                "-ar",
                "48000",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = crate::engine::Engine::start();
        let a = FileAudio::start(src.clone(), 0.0, false, false, engine.shared.clone()).unwrap();
        let path = dir.join(format!("vhs_test_file_audio_out_{}.wav", std::process::id()));
        *a.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_millis(2600));
        let sink = a.sink.lock().unwrap().take().unwrap();
        drop(a);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let secs = samples.len() as f32 / 2.0 / AUDIO_RATE as f32;
        let peak = samples.iter().fold(0f32, |m, v| m.max(v.abs()));
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&p);
        println!("{secs:.2} s, peak {peak:.3}");
        assert!((secs - 2.0).abs() < 0.35, "{secs}");
        assert!(peak > 0.01, "無音 {peak}");
    }

    /// 動画ファイルの音声を一時停止して再開したとき、音が戻る (出力デバイスが必要):
    /// `cargo test -p rarvs-gui file_audio_resumes_after_pause -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_audio_resumes_after_pause() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("vhs_test_resume_src_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=160x120:rate=30:duration=20",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=20",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = crate::engine::Engine::start();
        // 処理の遅れを挟まず、鳴っているかだけを見る
        let mut p = rarvs_ntsc::Params::default();
        p.audio.enabled = false;
        engine.set_params(p);
        engine
            .open(crate::engine::SourceSpec::Stream(crate::ffmpeg::StreamSpec::File {
                path: src.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();

        let cap = LiveAudio::start(LiveInput::Process(std::process::id()), false, engine.shared.clone()).unwrap();
        let path = dir.join(format!("vhs_test_resume_cap_{}.wav", std::process::id()));
        *cap.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_millis(1200));
        engine.set_paused(true).unwrap();
        // 一時停止中にテレビ方式と音声トラックを変える (再開時に開き直す経路)
        let mut q = rarvs_ntsc::Params::default();
        q.standard = rarvs_ntsc::TvStandard::Pal;
        q.audio.mode = rarvs_fx::params::AudioMode::Hifi;
        engine.set_params(q);
        std::thread::sleep(Duration::from_millis(800));
        engine.set_paused(false).unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        // 一時停止と再開を繰り返しても、毎回鳴る
        for _ in 0..3 {
            engine.set_paused(true).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            engine.set_paused(false).unwrap();
            std::thread::sleep(Duration::from_millis(800));
        }
        let sink = cap.sink.lock().unwrap().take().unwrap();
        let error = engine.shared.stats.lock().unwrap().error.clone();
        drop(cap);
        drop(engine);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let frames = samples.len() / 2;
        let win = AUDIO_RATE as usize / 10;
        let loudness = |start: usize| {
            let end = (start + win).min(frames);
            if start >= end {
                return 0.0;
            }
            let s = &samples[start * 2..end * 2];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        // 再開後 (一時停止の 2 秒後以降) と、何度も繰り返したあとに鳴っているか
        let after = loudness(2_600);
        let repeated = loudness(6_500);
        let before = loudness(600);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&p);
        println!(
            "captured {:.2} s: before {before:.4}, after {after:.4}, repeated {repeated:.4}, error {error:?}",
            frames as f32 / AUDIO_RATE as f32
        );
        assert!(before > 0.01, "再開前から無音 {before}");
        assert!(after > 0.01, "一時停止から再開しても音が戻らない {after}");
        assert!(repeated > 0.01, "一時停止の繰り返しで音が戻らない {repeated}");
    }

    /// 再生中にテレビ方式や音声トラックの方式を変えても、音が鳴り続ける (出力デバイスが必要):
    /// `cargo test -p rarvs-gui file_audio_survives_mode_changes -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_audio_survives_mode_changes() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("vhs_test_modes_src_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=160x120:rate=30:duration=10",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=10",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = crate::engine::Engine::start();
        engine
            .open(crate::engine::SourceSpec::Stream(crate::ffmpeg::StreamSpec::File {
                path: src.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();

        let cap = LiveAudio::start(LiveInput::Process(std::process::id()), false, engine.shared.clone()).unwrap();
        let path = dir.join(format!("vhs_test_modes_cap_{}.wav", std::process::id()));
        *cap.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_millis(1000));
        // テレビ方式を変える (入力と音声を開き直す)
        let mut p = rarvs_ntsc::Params::default();
        p.standard = rarvs_ntsc::TvStandard::Pal;
        engine.set_params(p.clone());
        std::thread::sleep(Duration::from_millis(1500));
        // 音声トラックの方式を変える (音声処理だけ作り直す)
        p.audio.mode = rarvs_fx::params::AudioMode::Hifi;
        engine.set_params(p);
        std::thread::sleep(Duration::from_millis(1500));
        // 再生中のシーク (出力デバイスは開き直さない)
        engine.seek(6.0).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let sink = cap.sink.lock().unwrap().take().unwrap();
        let error = engine.shared.stats.lock().unwrap().error.clone();
        drop(cap);
        drop(engine);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let frames = samples.len() / 2;
        let win = AUDIO_RATE as usize / 10;
        let loudness = |start: usize| {
            let end = (start + win).min(frames);
            if start >= end {
                return 0.0;
            }
            let s = &samples[start * 2..end * 2];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        let (base, after_std, after_mode) = (loudness(300), loudness(1_500), loudness(3_000));
        let after_seek = loudness(4_500);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&p);
        println!(
            "captured {:.2} s: base {base:.4}, after standard {after_std:.4}, after audio mode {after_mode:.4}, after seek {after_seek:.4}, error {error:?}",
            frames as f32 / AUDIO_RATE as f32
        );
        assert!(base > 0.01, "最初から無音 {base}");
        assert!(after_std > 0.01, "方式を変えると音が止まる {after_std}");
        assert!(after_mode > 0.01, "音声トラックを変えると音が止まる {after_mode}");
        assert!(after_seek > 0.01, "シークすると音が止まる {after_seek}");
    }

    /// 一時停止中にシークして再開しても音が戻る:
    /// `cargo test -p rarvs-gui file_audio_after_paused_seek -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_audio_after_paused_seek() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("vhs_test_pseek_src_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=160x120:rate=30:duration=10",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=10",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-shortest",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());
        let engine = crate::engine::Engine::start();
        engine
            .open(crate::engine::SourceSpec::Stream(crate::ffmpeg::StreamSpec::File {
                path: src.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();
        let cap = LiveAudio::start(LiveInput::Process(std::process::id()), false, engine.shared.clone()).unwrap();
        let path = dir.join(format!("vhs_test_pseek_cap_{}.wav", std::process::id()));
        *cap.sink.lock().unwrap() = Some(WavSink::create(path.clone()).unwrap());
        std::thread::sleep(Duration::from_millis(1000));
        engine.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        engine.seek(3.0).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        engine.set_paused(false).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        // 再生中に何度かシークする
        for t in [5.0, 2.0, 7.0] {
            engine.seek(t).unwrap();
            std::thread::sleep(Duration::from_millis(700));
        }
        // 終端近くへシークしてから先頭へ
        engine.seek(9.9).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        // 終わりで止まっているので、シークしてから再生する
        engine.seek(1.0).unwrap();
        engine.set_paused(false).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let sink = cap.sink.lock().unwrap().take().unwrap();
        let error = engine.shared.stats.lock().unwrap().error.clone();
        drop(cap);
        drop(engine);
        let p = sink.finish().unwrap().expect("音声なし");
        let bytes = std::fs::read(&p).unwrap();
        let samples: Vec<f32> = bytes[44..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let frames = samples.len() / 2;
        let win = AUDIO_RATE as usize / 10;
        let loudness = |start: usize| {
            let end = (start + win).min(frames);
            if start >= end {
                return 0.0;
            }
            let s = &samples[start * 2..end * 2];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&p);
        // 録音の終わりの 0.5 秒前 (シーク後の再生中) が鳴っている
        let tail = loudness(frames.saturating_sub(AUDIO_RATE as usize / 2));
        let resumed = loudness(AUDIO_RATE as usize * 14 / 5);
        println!(
            "captured {:.2} s: resumed {resumed:.4}, tail {tail:.4}, error {error:?}",
            frames as f32 / AUDIO_RATE as f32
        );
        assert!(resumed > 0.01, "一時停止中のシーク後に再開しても音が出ない {resumed}");
        assert!(tail > 0.01, "シークを繰り返すと音が止まる {tail}");
    }
}
