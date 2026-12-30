//! 取り込んだ信号のファイル (コンポジット・RF・TBC) の入力と、設定ウィザードの調査・試し読み。

use rarvs_composite::decoder::Decoder;
use rarvs_composite::frame::RgbaFrame;
use rarvs_ntsc::Params;
use rarvs_signalfile::{Decoded, FileInfo, Guess, Pcm, Quality, Reader, SampleFormat, SignalKind, SignalSpec, flac_info};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// 標本の取り出し方。FLAC は ffmpeg に展開させる
pub fn pcm(spec: &SignalSpec) -> Result<Pcm, String> {
    match spec.sample {
        SampleFormat::Flac => Ok(Pcm::flac(&spec.path, &flac_info(&spec.path)?, spec.channel, || Ok(crate::ffmpeg::command(&crate::ffmpeg::ffmpeg_path())))),
        _ => Pcm::raw(&spec.path, spec.sample, spec.channels, spec.channel),
    }
}

pub fn open(spec: &SignalSpec, seconds: f64) -> Result<Reader, String> {
    Reader::open(spec, || pcm(spec), seconds)
}

pub fn duration(spec: &SignalSpec) -> Option<f64> {
    match spec.kind {
        SignalKind::Tbc => open(spec, 0.0).ok()?.duration(),
        _ => Some(pcm(spec).ok()?.total? as f64 / spec.sample_rate),
    }
}

/// 先読みするフィールド数
const AHEAD: usize = 12;

/// 別スレッドで復号しながら読む信号
pub struct SignalStream {
    pub rx: Receiver<Result<Decoded, String>>,
    /// 出し終えた最後の 2 フィールド (一時停止で両方の偶奇を描き直せるように)
    shown: VecDeque<Decoded>,
}

impl SignalStream {
    pub fn open(spec: &SignalSpec, seconds: f64) -> Result<Self, String> {
        let reader = open(spec, seconds)?;
        let (tx, rx) = sync_channel(AHEAD);
        std::thread::Builder::new().name("signal-file".into()).spawn(move || read(reader, tx)).map_err(|e| e.to_string())?;
        Ok(Self { rx, shown: VecDeque::new() })
    }

    /// 出したフィールドを控える
    pub fn show(&mut self, d: Decoded) -> &Decoded {
        if self.shown.len() == 2 {
            self.shown.pop_front();
        }
        self.shown.push_back(d);
        self.shown.back().unwrap()
    }

    pub fn shown(&self) -> bool {
        !self.shown.is_empty()
    }

    /// 止めて出す絵
    pub fn hold(&mut self) -> HeldSignal {
        HeldSignal(self.shown.drain(..).collect())
    }
}

fn read(mut reader: Reader, tx: SyncSender<Result<Decoded, String>>) {
    while let Some(r) = reader.next_field().transpose() {
        let failed = r.is_err();
        // 受け手がなくなったら (閉じた・シークした) やめる
        if tx.send(r).is_err() || failed {
            break;
        }
    }
}

/// 止めている信号の、偶奇のそろった 2 フィールド
pub struct HeldSignal(Vec<Decoded>);

impl HeldSignal {
    /// 一時停止中のシーク先を読む
    pub fn peek(spec: &SignalSpec, seconds: f64) -> Result<Self, String> {
        let mut reader = open(spec, seconds)?;
        let mut fields = Vec::new();
        while fields.len() < 2
            && let Some(d) = reader.next_field()?
        {
            fields.push(d);
        }
        if fields.is_empty() { Err("シーク先のフレームを読めません".into()) } else { Ok(Self(fields)) }
    }

    /// `parity` の側のフィールド
    pub fn field(&self, parity: u8) -> Option<&Decoded> {
        self.0.iter().find(|d| d.field.parity == parity).or(self.0.last())
    }
}

/// 媒体の選択肢
#[derive(Serialize)]
pub struct Medium {
    id: &'static str,
    standard: rarvs_ntsc::timing::TvStandard,
    rf: rarvs_signalfile::RfParams,
}

#[tauri::command]
pub fn signal_media() -> Vec<Medium> {
    rarvs_signalfile::rf_presets().into_iter().map(|p| Medium { id: p.id, standard: p.standard, rf: p.rf }).collect()
}

#[tauri::command]
pub async fn signal_inspect(path: std::path::PathBuf) -> Result<FileInfo, String> {
    rarvs_signalfile::inspect(&path)
}

/// 中身を試しに復号して、読み方を推定する
#[tauri::command]
pub async fn signal_guess(path: std::path::PathBuf) -> Result<Option<Guess>, String> {
    let info = rarvs_signalfile::inspect(&path)?;
    tauri::async_runtime::spawn_blocking(move || rarvs_signalfile::guess(&info, pcm)).await.map_err(|e| e.to_string())?
}

/// 試し読みの結果 (絵の前に付ける JSON)
#[derive(Serialize)]
struct Preview {
    width: usize,
    height: usize,
    duration: Option<f64>,
    quality: Quality,
    /// 1 フィールドの復号にかかった時間 [ms]
    ms: f64,
    /// 実時間で再生できる時間 [ms]
    budget: f64,
}

/// 試し読みするフィールド数。受像機のくし形フィルタと色の PLL が落ち着くまで流す
const PREVIEW_FIELDS: usize = 8;

pub(crate) fn preview(spec: &SignalSpec, params: &Params, seconds: f64) -> Result<Vec<u8>, String> {
    let mut reader = open(spec, seconds)?;
    let std = spec.standard.spec();
    let (w, h) = std.image_size();
    let (mut decoder, mut out) = (Decoder::new(std), RgbaFrame::new(w, h));
    let (mut quality, mut times) = (Quality::default(), Vec::new());
    while times.len() < PREVIEW_FIELDS {
        let t = std::time::Instant::now();
        let Some(d) = reader.next_field()? else { break };
        times.push(t.elapsed().as_secs_f64() * 1e3);
        quality = d.quality;
        decoder.decode_field(&d.field, &params.decoder, false, &mut out);
    }
    if times.is_empty() {
        return Err("この位置には、復号できる長さの信号がありません".into());
    }
    // 最初は同期を探す時間や ffmpeg の起動を待つ時間を含むので、長い方の 2 つを除いて平均する
    times.sort_by(f64::total_cmp);
    let steady = &times[..times.len().saturating_sub(2).max(1)];
    let head = Preview {
        width: w,
        height: h,
        duration: reader.duration(),
        quality,
        ms: steady.iter().sum::<f64>() / steady.len() as f64,
        budget: 1e3 / std.field_rate as f64,
    };
    let json = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
    let mut bytes = (json.len() as u32).to_le_bytes().to_vec();
    bytes.extend(json);
    bytes.extend(&out.data);
    Ok(bytes)
}

/// `seconds` の位置を試しに復号する。戻り値は JSON の長さ (u32 LE)、JSON、RGBA の順
#[tauri::command]
pub async fn signal_preview(
    engine: tauri::State<'_, crate::engine::Engine>,
    spec: SignalSpec,
    seconds: f64,
) -> Result<tauri::ipc::Response, String> {
    let params = engine.shared.params.lock().unwrap().clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || preview(&spec, &params, seconds)).await.map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

/// 名前だけの表示用
pub fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
