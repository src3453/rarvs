mod crt;
mod debuglog;
mod deck;
mod decksound;
mod engine;
mod ffmpeg;
mod levels;
mod livein;
#[cfg(target_os = "macos")]
mod maccap;
#[cfg(not(windows))]
mod monitor;
mod muse;
mod osd;
mod outputs;
mod procaudio;
mod scope;
mod signal;
mod still;
mod syncview;
#[cfg(windows)]
mod wgc;
mod winlist;
mod wvhs;

use engine::{Engine, PlaybackInfo, SourceSpec, Stats};
use ffmpeg::{ScalingMethod, StreamSpec};
use outputs::{OutputInfo, OutputKind};
use rarvs_livein::ndi;
#[cfg(windows)]
use rarvs_livein::spout;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State};
use tauri::ipc::Response;
use rarvs_core::aspect::{FOUR_THREE, SIXTEEN_NINE};
use rarvs_core::timecode::Timecode;
use rarvs_osd::{OsdScene, SceneInput, Screen};
use rarvs_ntsc::Params;
use rarvs_ntsc::params::{OsdParams, TvStandard};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
enum OpenRequest {
    Pattern,
    Smpte,
    Ebu,
    Camera {
        device: String,
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<u32>,
        #[serde(default)]
        scaling: ScalingMethod,
    },
    Window {
        title: String,
        #[serde(default)]
        hwnd: Option<u64>,
        #[serde(default = "yes")]
        capture_audio: bool,
        #[serde(default = "yes")]
        monitor_audio: bool,
        crop_x: u32,
        crop_y: u32,
        crop_width: u32,
        crop_height: u32,
        #[serde(default)]
        scaling: ScalingMethod,
    },
    Ndi {
        name: String,
        #[serde(default = "yes")]
        capture_audio: bool,
        #[serde(default = "yes")]
        monitor_audio: bool,
        #[serde(default)]
        scaling: ScalingMethod,
    },
    Spout {
        name: String,
        #[serde(default)]
        scaling: ScalingMethod,
    },
    /// 拡張子で画像/動画を判別する
    File {
        path: PathBuf,
    },
    /// 取り込んだ信号のファイル (設定ウィザードで決めた読み方)
    Signal {
        spec: Box<rarvs_signalfile::SignalSpec>,
    },
}

fn yes() -> bool {
    true
}

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp", "exr"];

#[tauri::command]
fn get_params(engine: State<'_, Engine>) -> Params {
    engine.shared.params.lock().unwrap().clone()
}

#[tauri::command]
fn default_params() -> Params {
    Params::default()
}

#[tauri::command]
fn set_params(engine: State<'_, Engine>, params: Params) {
    engine.set_params(params);
}

/// デッキのメニュー表示 (OSD マークアップ)。None で消す
#[tauri::command]
fn set_menu_osd(engine: State<'_, Engine>, markup: Option<String>) {
    engine.set_menu(markup);
}

/// 設定の ffmpeg パス。None / 空で既定 (内蔵 → PATH) に戻す
#[tauri::command]
fn set_ffmpeg_path(path: Option<String>) -> ffmpeg::FfmpegInfo {
    ffmpeg::set_custom_ffmpeg(path);
    ffmpeg::ffmpeg_info()
}

/// 録画・書き出しの映像コーデック
#[tauri::command]
fn set_video_codec(codec: ffmpeg::VideoCodec) {
    ffmpeg::set_video_codec(codec);
}

#[tauri::command]
fn get_ffmpeg_info() -> ffmpeg::FfmpegInfo {
    ffmpeg::ffmpeg_info()
}

#[tauri::command]
async fn list_cameras() -> Result<Vec<String>, String> {
    ffmpeg::list_cameras()
}

/// キャプチャできるウィンドウの一覧 (手前にあるものから)
#[tauri::command]
async fn list_windows() -> Result<Vec<winlist::WindowInfo>, String> {
    winlist::list_windows()
}

/// ネットワーク上の NDI ソースの名前。ランタイムがなければエラー
#[tauri::command]
async fn list_ndi_sources() -> Result<Vec<String>, String> {
    ndi::list_sources()
}

/// Spout の送信元 (Windows 以外なら null)
#[cfg(windows)]
#[tauri::command]
async fn list_spout_senders() -> Option<Vec<spout::SenderInfo>> {
    Some(spout::list_senders())
}

#[cfg(not(windows))]
#[tauri::command]
async fn list_spout_senders() -> Option<Vec<()>> {
    None
}

/// 送信中の NDI / Spout 出力
#[tauri::command]
fn list_outputs(engine: State<'_, Engine>) -> Vec<OutputInfo> {
    engine.shared.outputs.list()
}

/// 処理した映像 (NDI は音声も) の送信を始める。`square` なら正方画素に直して送る
#[tauri::command]
async fn start_output(
    engine: State<'_, Engine>,
    kind: OutputKind,
    name: String,
    square: bool,
) -> Result<OutputInfo, String> {
    engine.shared.outputs.start(kind, &name, square)
}

#[tauri::command]
async fn stop_output(engine: State<'_, Engine>, kind: OutputKind) -> Result<(), String> {
    engine.shared.outputs.stop(kind);
    Ok(())
}

#[tauri::command]
async fn open_source(engine: State<'_, Engine>, req: OpenRequest) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if let OpenRequest::Camera { .. } = &req {
        maccap::request_camera_access()?;
    }
    // 映像入力の配置 (引き伸ばし / アスペクト比維持 / オリジナルサイズ) は設定から取る
    let fit = engine.shared.params.lock().unwrap().source.effective();
    let spec = match req {
        OpenRequest::Pattern => SourceSpec::Pattern,
        OpenRequest::Smpte => SourceSpec::SmpteBars,
        OpenRequest::Ebu => SourceSpec::EbuBars,
        OpenRequest::Camera {
            device,
            width,
            height,
            fps,
            scaling,
        } => SourceSpec::Stream(StreamSpec::Camera {
            device,
            width,
            height,
            fps,
            scaling,
            fit,
        }),
        OpenRequest::Window {
            title,
            hwnd,
            capture_audio,
            monitor_audio,
            crop_x,
            crop_y,
            crop_width,
            crop_height,
            scaling,
        } => SourceSpec::Stream(StreamSpec::Window {
            title,
            hwnd,
            capture_audio,
            monitor_audio,
            crop_x,
            crop_y,
            crop_width,
            crop_height,
            scaling,
            fit,
        }),
        OpenRequest::Ndi {
            name,
            capture_audio,
            monitor_audio,
            scaling,
        } => SourceSpec::Stream(StreamSpec::Ndi {
            name,
            capture_audio,
            monitor_audio,
            scaling,
            fit,
        }),
        OpenRequest::Spout { name, scaling } => {
            SourceSpec::Stream(StreamSpec::Spout { name, scaling, fit })
        }
        OpenRequest::Signal { spec } => SourceSpec::Signal { spec, start: 0.0 },
        OpenRequest::File { path } => {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if IMAGE_EXTS.contains(&ext.as_str()) {
                SourceSpec::Image(path)
            } else {
                SourceSpec::Stream(StreamSpec::File {
                    path,
                    looped: false,
                    realtime: true,
                    start: 0.0,
                    fit,
                })
            }
        }
    };
    engine.open(spec)
}

/// `after` より新しいフレームがあれば返す (なければ空)。
#[tauri::command]
async fn get_frame(engine: State<'_, Engine>, after: u64) -> Result<Response, String> {
    let slot = engine.shared.frame.lock().unwrap();
    if slot.id > after {
        Ok(Response::new(slot.bytes.clone()))
    } else {
        Ok(Response::new(Vec::new()))
    }
}

/// コンポジット信号を見る表示を開いた・閉じた (どれかが開いている間だけエンジンがコンポジット信号を写す)。
/// `who` は表示ごとのビット (1 = オシロスコープ、2 = 生信号ビュー、4 = オシロスコープで受像機の中の信号も見る)
#[tauri::command]
fn set_scope_active(engine: State<'_, Engine>, active: bool, who: Option<u32>) {
    use std::sync::atomic::Ordering;
    let bit = who.unwrap_or(1);
    let flags = &engine.shared.scope_active;
    let now = if active {
        flags.fetch_or(bit, Ordering::Relaxed) | bit
    } else {
        flags.fetch_and(!bit, Ordering::Relaxed) & !bit
    };
    if now == 0 {
        engine.shared.scope.lock().unwrap().clear();
    }
}

/// 生信号ビュー: 最近のフィールドのコンポジット信号をデコードせずに画像にする。
/// `after` より新しいフィールドがなければ空。形式は `syncview::SyncImage::to_bytes`
#[tauri::command]
async fn get_sync_view(
    engine: State<'_, Engine>,
    after: u64,
    width: f64,
    phase: f64,
    frame: bool,
    anchor: u8,
    sync: bool,
    pre_lines: f64,
    hold: Option<f64>,
) -> Result<Response, String> {
    let fields = {
        let ring = engine.shared.scope.lock().unwrap();
        let f = ring.newer(0, scope::RING_FIELDS);
        if f.last().is_none_or(|l| l.id <= after) && after != 0 {
            return Ok(Response::new(Vec::new()));
        }
        // 1 フレーム + 前後の余白を、垂直同期がどこにあっても取れるだけ
        let n = f.len().min(if frame { 6 } else { 4 });
        f[f.len() - n..].to_vec()
    };
    // anchor: 0 = 第 1 フィールド、1 = 第 2 フィールド、それ以外 = どちらでも
    let anchor = match anchor {
        0 => syncview::Anchor::Field1,
        1 => syncview::Anchor::Field2,
        _ => syncview::Anchor::Either,
    };
    let req = syncview::SyncViewReq {
        width,
        phase,
        frame,
        anchor,
        sync,
        pre_lines,
        hold,
    };
    Ok(Response::new(
        syncview::render(&fields, &req).map_or_else(Vec::new, |i| i.to_bytes()),
    ))
}

/// `after` より新しいフィールド (新しい方から最大 `max_fields`) の、ライン番号 `line` から `count` ラインの
/// 信号 (`channels` は `scope` のビットの和)。形式は `scope::extract`
#[tauri::command]
async fn get_scope_lines(
    engine: State<'_, Engine>,
    after: u64,
    channels: u32,
    line: usize,
    count: usize,
    max_fields: usize,
) -> Result<Response, String> {
    let fields = engine
        .shared
        .scope
        .lock()
        .unwrap()
        .newer(after, max_fields.min(scope::RING_FIELDS));
    Ok(Response::new(scope::extract(&fields, channels, line, count)))
}

/// 音声のオシロスコープを開いた・閉じた
#[tauri::command]
fn set_audio_scope_active(engine: State<'_, Engine>, active: bool) {
    engine.shared.audio_levels.set_scope(active);
}

/// 鳴らしている音声のうち、通算 `after` フレーム目より後 (最大で直近 1 秒)。リトルエンディアン:
/// `終わりの通算フレーム: u64, サンプル周波数: u32, 予備: u32, f32 (左右交互)`
#[tauri::command]
async fn get_audio_scope(engine: State<'_, Engine>, after: u64) -> Result<Response, String> {
    let (end, samples) = engine.shared.audio_levels.scope_since(after);
    let mut out = Vec::with_capacity(16 + samples.len() * 4);
    out.extend_from_slice(&end.to_le_bytes());
    out.extend_from_slice(&ffmpeg::AUDIO_RATE.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend(samples.iter().flat_map(|v| v.to_le_bytes()));
    Ok(Response::new(out))
}

#[tauri::command]
fn get_stats(engine: State<'_, Engine>) -> Stats {
    let stats = engine.shared.stats.lock().unwrap().clone();
    // 画面に出るエラーが変わったらログにも残す
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if *last != stats.error {
        if let Some(e) = &stats.error {
            debuglog::push("error", e);
        }
        *last = stats.error.clone();
    }
    stats
}

/// 統計をまとめる間隔 [ms] (GUI の「更新間隔」)
#[tauri::command]
fn set_stats_interval(engine: State<'_, Engine>, ms: u32) {
    engine.shared.set_stats_interval(ms);
}

/// CRT シェーダーの状態 (読み込んだプリセットとそのパラメータ)
#[tauri::command]
fn get_crt_info(engine: State<'_, Engine>) -> crt::CrtInfo {
    engine.shared.crt_info.lock().unwrap().clone()
}

/// CRT シェーダーを読み直す
#[tauri::command]
fn reload_crt(engine: State<'_, Engine>) {
    engine
        .shared
        .crt_reload
        .store(true, std::sync::atomic::Ordering::Release);
}

/// プレビュー画面の高さ [物理 px]。CRT シェーダーはこの大きさで描く
#[tauri::command]
fn set_viewport(engine: State<'_, Engine>, height: u32) {
    engine
        .shared
        .viewport_height
        .store(height, std::sync::atomic::Ordering::Relaxed);
}

#[tauri::command]
async fn start_recording(engine: State<'_, Engine>, path: PathBuf) -> Result<(), String> {
    engine.start_recording(path)
}

#[tauri::command]
async fn stop_recording(engine: State<'_, Engine>) -> Result<(), String> {
    engine.stop_recording()
}

/// 動画ファイルの再生位置 (再生していない・ファイル以外なら duration は null)
#[tauri::command]
fn get_playback(engine: State<'_, Engine>) -> PlaybackInfo {
    engine.shared.playback_info()
}

/// 動画ファイルの再生を一時停止する / 再開する
#[tauri::command]
async fn playback_pause(engine: State<'_, Engine>, paused: bool) -> Result<(), String> {
    engine.set_paused(paused)
}

/// デッキの動作 (再生 / 早送り / 巻き戻し / スチル) を切り替える
#[tauri::command]
async fn playback_mode(engine: State<'_, Engine>, mode: rarvs_ntsc::tape::deck::TapeMode) -> Result<(), String> {
    engine.set_tape_mode(mode)
}

/// 動画ファイルを `seconds` 秒へシークする
#[tauri::command]
async fn playback_seek(engine: State<'_, Engine>, seconds: f64) -> Result<(), String> {
    engine.seek(seconds)
}

/// モニター (スピーカー) の音量 (0..4 の倍率)。録音・書き出しの音声には掛からない
#[tauri::command]
fn set_monitor_volume(engine: State<'_, Engine>, volume: f32) {
    engine.shared.set_monitor_volume(volume);
}

/// デッキの動作音の設定。録画・書き出しには `record` のときだけ入れる
#[tauri::command]
fn set_deck_sound(engine: State<'_, Engine>, settings: decksound::DeckSoundSettings) {
    let volume = if settings.volume.is_finite() { settings.volume.clamp(0.0, 1.0) } else { 0.0 };
    let low_pass = if settings.low_pass > 0.0 { settings.low_pass.clamp(100.0, 20_000.0) } else { 0.0 };
    *engine.shared.deck_sound.lock().unwrap() = decksound::DeckSoundSettings { volume, low_pass, ..settings };
}

#[tauri::command]
fn start_export(
    app: tauri::AppHandle,
    engine: State<'_, Engine>,
    input: PathBuf,
    output: PathBuf,
) -> Result<(), String> {
    engine.start_export(app, input, output)
}

#[tauri::command]
fn cancel_export(engine: State<'_, Engine>) {
    engine.cancel_export();
}

#[tauri::command]
async fn save_preset(path: PathBuf, params: Params) -> Result<(), String> {
    let s = serde_json::to_string_pretty(&params).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| e.to_string())
}

#[tauri::command]
async fn load_preset(path: PathBuf) -> Result<Params, String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

/// OSD だけの設定ファイル
#[tauri::command]
async fn save_osd(path: PathBuf, osd: OsdParams) -> Result<(), String> {
    let s = serde_json::to_string_pretty(&osd).map_err(|e| e.to_string())?;
    std::fs::write(path, s).map_err(|e| e.to_string())
}

/// プリセット (全体の設定) を渡されたら、その中の OSD を読む
#[tauri::command]
async fn load_osd(path: PathBuf) -> Result<OsdParams, String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut v: serde_json::Value = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    if let Some(osd) = v.get_mut("osd") {
        v = osd.take();
    }
    if v.get("elements").is_none() && v.get("markup").is_none() {
        return Err("OSD の設定が入っていません".into());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// OSD の要素が画面のどこに出るか (エディタの枠)
#[derive(serde::Serialize)]
struct OsdLayout {
    width: usize,
    height: usize,
    /// マークアップの `<pos=X,Y>` の座標の範囲
    markup: (usize, usize),
    /// 要素と同じ順の (左, 上, 右, 下) [画素]。描くものがなければ null
    rects: Vec<Option<[i32; 4]>>,
}

#[tauri::command]
async fn osd_layout(engine: State<'_, Engine>, params: OsdParams, standard: TvStandard, hd: bool, wide: bool) -> Result<OsdLayout, String> {
    // スクリプトの値と時刻は、いま映っているものに合わせる
    let playout = engine.shared.director.lock().unwrap().playout();
    // 書体を読み直さないよう使い回す
    static SCENE: Mutex<Option<(Screen, OsdScene)>> = Mutex::new(None);
    let screen = if hd {
        osd::hd_screen(muse::FORMAT.size)
    } else {
        osd::sd_screen(standard.spec(), if wide { SIXTEEN_NINE } else { FOUR_THREE })
    };
    let mut slot = SCENE.lock().unwrap();
    if slot.as_ref().is_none_or(|s| s.0 != screen) {
        *slot = Some((screen, OsdScene::new(screen)));
    }
    let scene = &mut slot.as_mut().unwrap().1;
    let input = SceneInput { field_index: 0, timecode: Timecode::from_frame(screen.timecode, 0), audio: None };
    let rects = scene.rects(&params, &input, &playout);
    Ok(OsdLayout { width: screen.width, height: screen.height, markup: screen.markup_size, rects })
}

/// 出ている OSD のページと、スクリプトの状態
#[tauri::command]
fn osd_status(engine: State<'_, Engine>) -> rarvs_osd::director::Status {
    let params = engine.shared.params.lock().unwrap();
    engine.shared.director.lock().unwrap().status(&params.osd)
}

/// OSD のページを手動で出す・消す。消すと、条件に任せた状態に戻る
#[tauri::command]
fn osd_cue(engine: State<'_, Engine>, page: String, show: bool) {
    let cue = if show { rarvs_osd::Cue::Restart } else { rarvs_osd::Cue::Auto };
    engine.shared.director.lock().unwrap().cue(&page, cue);
}

/// 編集のため、条件によらず `page` だけを出す。`on` が false なら実際の動作に戻す
#[tauri::command]
fn osd_preview(engine: State<'_, Engine>, on: bool, page: Option<String>) {
    engine.shared.director.lock().unwrap().set_preview(on.then_some(page));
}

/// フォントファイルを読めるか確かめ、フォント名を返す
#[tauri::command]
async fn check_font(path: String, index: u32) -> Result<String, String> {
    rarvs_osd::face::describe(&path, index)
}

/// 起動時の表示モード (`--simple` / `--detail` / `--mode simple|detail`)。
/// 指定がなければフロントエンドが前回の選択 (localStorage) を復元する。
#[derive(Clone, Copy, PartialEq, Eq)]
enum StartupMode {
    Simple,
    Detail,
}

impl StartupMode {
    fn as_str(self) -> &'static str {
        match self {
            StartupMode::Simple => "simple",
            StartupMode::Detail => "detail",
        }
    }
}

fn startup_mode_from(value: &str) -> Option<StartupMode> {
    match value {
        "simple" => Some(StartupMode::Simple),
        "detail" => Some(StartupMode::Detail),
        _ => None,
    }
}

fn parse_startup_mode(args: impl IntoIterator<Item = String>) -> Option<StartupMode> {
    let mut mode = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--simple" => mode = Some(StartupMode::Simple),
            "--detail" => mode = Some(StartupMode::Detail),
            "--mode" => mode = args.next().as_deref().and_then(startup_mode_from).or(mode),
            other => {
                if let Some(value) = other.strip_prefix("--mode=") {
                    mode = startup_mode_from(value).or(mode);
                }
            }
        }
    }
    mode
}

/// コマンドラインで指定された起動時の表示モード (指定がなければ null)
#[tauri::command]
fn startup_mode(mode: State<'_, Option<StartupMode>>) -> Option<String> {
    mode.inner().as_ref().map(|m| m.as_str().to_owned())
}

/// デバッグコンソールに溜まっているログ (直近分)
#[tauri::command]
fn debug_log_snapshot() -> Vec<debuglog::LogLine> {
    debuglog::snapshot()
}

#[tauri::command]
fn debug_log_clear() {
    debuglog::clear();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let start_mode = parse_startup_mode(std::env::args().skip(1));
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        debuglog::push("panic", &info.to_string());
        default_hook(info);
    }));
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Engine::start())
        .manage(start_mode)
        .setup(|app| {
            debuglog::init(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            debug_log_snapshot,
            debug_log_clear,
            get_params,
            default_params,
            set_params,
            set_menu_osd,
            set_ffmpeg_path,
            get_ffmpeg_info,
            set_video_codec,
            list_cameras,
            list_windows,
            list_ndi_sources,
            list_spout_senders,
            list_outputs,
            start_output,
            stop_output,
            open_source,
            signal::signal_media,
            signal::signal_inspect,
            signal::signal_guess,
            signal::signal_preview,
            get_frame,
            get_scope_lines,
            set_audio_scope_active,
            get_audio_scope,
            set_scope_active,
            get_sync_view,
            get_stats,
            set_stats_interval,
            start_recording,
            stop_recording,
            get_playback,
            playback_pause,
            playback_mode,
            playback_seek,
            set_monitor_volume,
            set_deck_sound,
            start_export,
            cancel_export,
            save_preset,
            load_preset,
            save_osd,
            load_osd,
            osd_layout,
            osd_status,
            osd_cue,
            osd_preview,
            check_font,
            get_crt_info,
            reload_crt,
            set_viewport,
            startup_mode,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            // 送信元の一覧に名前を残さないように、送信を終えてから閉じる
            if let tauri::RunEvent::Exit = event {
                app.state::<Engine>().shared.outputs.stop_all();
            }
        });
}
