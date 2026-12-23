//! ライブ入力の音声を取り込む: アプリの音 (WASAPI のプロセスループバック、Windows 10 2004 以降) と NDI。

use crate::AUDIO_RATE;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface, implement};

/// このスレッドで COM を使えるようにする。捨てると戻す
struct Com(bool);

impl Com {
    fn new() -> Self {
        crate::keep_com();
        // 別の方式で初期化済みなら失敗するが、そのまま使える
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// 48 kHz / 2ch / f32
pub fn format() -> WAVEFORMATEX {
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

/// ライブ音声の取り込み元
pub enum LiveInput {
    /// プロセス (と子プロセス)
    Process(u32),
    /// NDI のソース名
    Ndi(String),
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

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
    /// 上のものより後に片付ける
    _com: Com,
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
    let com = Com::new();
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
            _com: com,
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

/// 開いた取り込み元。開いたスレッドで読む
pub enum Feed {
    Process(Capture),
    Ndi(crate::ndi::AudioReceiver),
}

impl Feed {
    pub fn open(input: LiveInput) -> Result<Self, String> {
        match input {
            LiveInput::Process(pid) => open_capture(pid).map(Self::Process),
            LiveInput::Ndi(name) => crate::ndi::AudioReceiver::open(&name).map(Self::Ndi),
        }
    }

    /// 届いた音声を `buf` に足す (48 kHz ステレオ、インターリーブ)。最大 20 ms 待つ
    pub fn read(&mut self, buf: &mut Vec<f32>) -> Result<(), String> {
        match self {
            Self::Process(c) => c.read(buf),
            Self::Ndi(r) => {
                r.read(buf, 20);
                Ok(())
            }
        }
    }
}
