//! 処理スレッド。入力の取得 → パイプライン → プレビュー/録画への出力を回す。

use crate::crt::{Crt, CrtInfo};
use crate::deck::{self, DeckRun, Handoff};
use crate::decksound::{DeckSoundOutput, DeckSoundSettings, DeckTrack};
use crate::ffmpeg::{
    AUDIO_RATE, AudioTrack, FrameStream, Recorder, StreamFrame, StreamSpec, VideoFormat,
    probe_duration, process_audio,
};
use crate::osd::{RouteOsd, hd_screen, sd_screen};
use rarvs_osd::params::OsdTransport;
use rarvs_osd::{SharedDirector, Signals};
use crate::outputs::Outputs;
use crate::muse::{HdChain, MuseChain, MuseIn, MuseOwnedIn, MuseWorker};
use crate::scope::{self, ScopeField, ScopeRing};
use crate::signal::{self, HeldSignal, SignalStream};
use crate::still::{Raster, Still, StillFrame};
use rarvs_composite::rawout::{RawChannel, RawOptions, RawWriter, SampleFormat, describe};
use rarvs_core::aspect;
use rarvs_decksound::deck::{DeckState, Mechanism, seconds_to_settle};
use rarvs_decksound::layers::Motion;
use rarvs_dvdvideo::{DvdFormat, DvdSim};
use rarvs_fx::audio::AudioProcessor;
use rarvs_ced::{CedFormat, CedSim, CedStats};
use rarvs_ld::{LdFormat, LdSim};
use rarvs_ntsc::pipeline::LdTimecode;
use rarvs_ntsc::adjust::InputAdjust;
use rarvs_ntsc::params::{InputParams, SourceParams};
use rarvs_ntsc::tape::deck::TapeMode;
use rarvs_ntsc::tape::tracking::{self, Tracking};
use rarvs_ntsc::{Params, Pipeline, RgbFrame, RgbaFrame, Standard};
use rarvs_signalfile::{Quality, SignalSpec};
use rarvs_vcd::{VcdFormat, VcdSim};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// VHS パイプラインの先頭と同じ入力画質調整を HD 経路にも適用する。
fn adjust_hd_input(
    adjust: &mut InputAdjust,
    input: MuseIn<'_>,
    params: &InputParams,
) -> MuseOwnedIn {
    if InputAdjust::is_identity(params) {
        return match input {
            MuseIn::Rgb(frame) => MuseOwnedIn::Rgb(frame.clone()),
            MuseIn::Linear(frame) => MuseOwnedIn::Linear(frame.clone()),
        };
    }
    match input {
        MuseIn::Rgb(frame) => MuseOwnedIn::Rgb(adjust.process_rgb(frame, params).clone()),
        MuseIn::Linear(frame) => MuseOwnedIn::Linear(adjust.process_linear(frame, params).clone()),
    }
}

/// YIQ テスト信号を RGB に戻す (DVD の入力に使う)。
fn yiq_to_rgb(src: &rarvs_composite::frame::YiqFrame) -> RgbFrame {
    let mut out = RgbFrame::new(src.width, src.height);
    for (o, v) in out.data.chunks_exact_mut(3).zip(&src.data) {
        let [y, i, q] = *v;
        let r = (y + 0.956 * i + 0.621 * q).clamp(0.0, 1.0);
        let g = (y - 0.272 * i - 0.647 * q).clamp(0.0, 1.0);
        let b = (y - 1.106 * i + 1.703 * q).clamp(0.0, 1.0);
        o[0] = (r * 255.0 + 0.5) as u8;
        o[1] = (g * 255.0 + 0.5) as u8;
        o[2] = (b * 255.0 + 0.5) as u8;
    }
    out
}

/// 8 bit RGB を DVD の入力 (0..1 の浮動小数点) にする。バッファは使い回す。
fn rgb_to_video(src: &RgbFrame, out: &mut rarvs_ntsc::VideoFrame) {
    if out.width != src.width || out.height != src.height {
        *out = rarvs_ntsc::VideoFrame::new(src.width, src.height);
    }
    for (o, px) in out.data.chunks_exact_mut(3).zip(src.data.chunks_exact(3)) {
        o[0] = px[0] as f32 / 255.0;
        o[1] = px[1] as f32 / 255.0;
        o[2] = px[2] as f32 / 255.0;
    }
}

/// DVD プレイヤーの RGB 出力 (0..1) を表示用の RGBA にする。
fn video_to_rgba(src: &rarvs_ntsc::VideoFrame, out: &mut RgbaFrame) {
    if out.width != src.width || out.height != src.height {
        *out = RgbaFrame::new(src.width, src.height);
    }
    for (o, px) in out.data.chunks_exact_mut(4).zip(src.data.chunks_exact(3)) {
        o[0] = (px[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        o[1] = (px[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        o[2] = (px[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        o[3] = 255;
    }
}

use crate::levels::{AudioLevels, Envelope};
use crate::procaudio::{FileAudio, WavSink};
#[cfg(windows)]
use crate::procaudio::{LiveAudio, LiveInput};

/// 入力の音声 (ウィンドウのアプリ・NDI は Windows のみ / 動画ファイル)。捨てると止まる
enum SourceAudio {
    #[cfg(windows)]
    Live(LiveAudio),
    File(FileAudio),
}

impl SourceAudio {
    fn sink(&self) -> &Arc<Mutex<Option<WavSink>>> {
        match self {
            #[cfg(windows)]
            Self::Live(a) => &a.sink,
            Self::File(a) => &a.sink,
        }
    }
}

/// 録画中のファイル。音声を入れるときは映像を一時ファイルに書き、終わりに音声と多重化する
struct Recording {
    rec: Recorder,
    mux: Option<Mux>,
    /// 書いたフレーム数と、1 秒あたりのフレーム数
    frames: u64,
    rate: (u32, u32),
}

struct Mux {
    output: PathBuf,
    video: PathBuf,
    /// 入力の音声の書き込み先
    sink: Option<Arc<Mutex<Option<WavSink>>>>,
    /// デッキの動作音
    deck: Option<DeckTrack>,
    kbps: u32,
    mono: bool,
}

fn temp_path(tag: &str, ext: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("vhs_{tag}_{}_{nanos}.{ext}", std::process::id()))
}

/// `frames` フレームぶんの音声のサンプル数
fn audio_samples(frames: u64, rate: (u32, u32)) -> u64 {
    (frames as u128 * AUDIO_RATE as u128 * rate.1 as u128 / rate.0 as u128) as u64
}

impl Recording {
    /// `deck` ならデッキの動作音も入れる
    fn start(
        path: PathBuf,
        fmt: VideoFormat,
        square: Option<(u32, u32)>,
        audio: Option<&SourceAudio>,
        deck: bool,
        params: &Params,
    ) -> Result<Self, String> {
        let rate = fmt.rate;
        if audio.is_none() && !deck {
            return Ok(Self { rec: Recorder::start(&path, None, fmt, square)?, mux: None, frames: 0, rate });
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_string();
        let video = temp_path("rec", &ext);
        let wav = audio.map(|_| WavSink::create(temp_path("rec_audio", "wav"))).transpose()?;
        let rec = Recorder::start(&video, None, fmt, square)?;
        let sink = audio.map(|a| {
            *a.sink().lock().unwrap() = wav;
            a.sink().clone()
        });
        let mux = Mux {
            output: path,
            video,
            sink,
            deck: deck.then(DeckTrack::default),
            kbps: params.audio.codec_kbps,
            mono: params.audio.mono,
        };
        Ok(Self { rec, mux: Some(mux), frames: 0, rate })
    }

    /// 入力の音声も録っている
    fn has_audio(&self) -> bool {
        self.mux.as_ref().is_some_and(|m| m.sink.is_some())
    }

    /// 1 フレーム書く。`deck` はそのときのデッキの状態
    fn push(&mut self, rgba: &[u8], deck: DeckState) -> bool {
        if let Some(t) = self.mux.as_mut().and_then(|m| m.deck.as_mut()) {
            t.push(audio_samples(self.frames, self.rate), deck);
        }
        self.frames += 1;
        self.rec.push(rgba)
    }

    fn display_path(&self) -> String {
        self.mux.as_ref().map_or(&self.rec.path, |m| &m.output).display().to_string()
    }

    fn finish(self) -> Result<(), String> {
        let r = self.rec.finish();
        let Some(m) = self.mux else { return r };
        let video = TempFile(m.video);
        let tape = m.sink.and_then(|s| s.lock().unwrap().take()).map(WavSink::finish).transpose();
        let tape = match tape {
            Ok(t) => t.flatten().map(TempFile),
            Err(e) => {
                let _ = std::fs::rename(&video.0, &m.output);
                return r.and(Err(e));
            }
        };
        r?;
        // 動作音を混ぜられなくても、録画は残す
        let mut mixed = Ok(None);
        if let Some(deck) = m.deck.filter(DeckTrack::audible) {
            let out = TempFile(temp_path("rec_mix", "wav"));
            let len = audio_samples(self.frames, self.rate);
            mixed = deck.mix(tape.as_ref().map(|t| t.0.as_path()), 0, len, &out.0, &AtomicBool::new(false)).map(|_| Some(out));
        }
        let audio = mixed.as_ref().ok().and_then(|t| t.as_ref()).or(tape.as_ref());
        match audio {
            Some(a) => crate::ffmpeg::mux_audio(&video.0, &a.0, &m.output, m.kbps, m.mono)?,
            None => std::fs::copy(&video.0, &m.output).map(|_| ()).map_err(|e| e.to_string())?,
        }
        mixed.map(|_| ())
    }
}

/// 入出力の形式。MUSE ならそのフレーム、そうでなければテレビ方式のフィールド
fn video_format(tv: &Standard, muse: bool) -> VideoFormat {
    if muse {
        crate::muse::FORMAT
    } else {
        VideoFormat::of(tv)
    }
}

/// 録画・書き出しの形式。最終画面の縦横比 ([`OutputParams::screen_aspect`]) を反映する。
fn output_format(base: VideoFormat, source_aspect: (u32, u32), p: &Params) -> VideoFormat {
    let target = p.output.screen_aspect.ratio().unwrap_or(source_aspect);
    let mut fmt = base;
    if let Some((w, h)) = aspect::converted_size(
        base.size.0,
        base.size.1,
        source_aspect,
        p.output.screen_aspect,
    ) {
        fmt.size = (w, h);
    }
    fmt.aspect = target;
    fmt
}

/// 今の経路の出力の表示縦横比 (ピクセルの縦横比ではなく、画面としての縦横比)。
fn source_aspect(p: &Params) -> (u32, u32) {
    if p.hd() {
        aspect::SIXTEEN_NINE
    } else if p.ld.enabled || p.ced.enabled {
        aspect::FOUR_THREE
    } else if p.dvd.enabled {
        p.dvd.aspect.ratio()
    } else {
        aspect::FOUR_THREE
    }
}

/// 静止画を置く画面
fn raster(tv: &Standard, muse: bool) -> Raster {
    if muse {
        crate::muse::raster()
    } else {
        Raster::of(tv)
    }
}

/// フロントエンドへ渡すフレーム。先頭 24 バイトがヘッダ
/// (id: u64, w: u32, h: u32, aspect_w: u32, aspect_h: u32)、以降 RGBA。
/// `aspect_w / aspect_h` は表示の縦横比 (画素の縦横比ではない)。
/// CRT シェーダーを掛けたときは、その後ろに元の画像 (w: u32, h: u32, RGBA) が続く (スコープ用)。
pub struct FrameSlot {
    pub id: u64,
    pub bytes: Vec<u8>,
}

/// GUI に渡す統計。
///
/// `camera_ms`〜`crt_ms` は直近の更新区間における **1 フィールドあたりの平均** [ms]。
/// MPEG の経路は符号化するフィールドと表示だけのフィールドで処理時間が大きく違うため、
/// 瞬時の値をそのまま出すとサンプリングのたびに跳ねる (区間の平均で報告する)。
#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub source: String,
    /// 読み込み中の動画ファイルのパス (動画以外なら None)。書き出しの入力の既定に使う
    pub video_path: Option<String>,
    pub fields_per_sec: f32,
    pub camera_ms: f32,
    pub encode_ms: f32,
    pub tape_ms: f32,
    pub rf_ms: f32,
    pub decode_ms: f32,
    pub capture_ms: f32,
    pub crt_ms: f32,
    /// CRT シェーダーの状態 (`get_crt_info`) が変わるたびに増える
    pub crt_version: u64,
    /// MUSE の経路を通している (encode_ms / decode_ms は MUSE の 1 フレームぶん)
    pub muse: bool,
    /// DVD-Video の経路を通している (codec_q / codec_kbit は MPEG-2 / MPEG-1 のもの)
    pub dvd: bool,
    /// DVD-Video の画素処理を GPU で行っている
    pub dvd_gpu: bool,
    /// Video CD の経路を通している (codec_q / codec_kbit は MPEG-1 のもの)
    pub vcd: bool,
    /// LaserDisc の経路を通している
    pub ld: bool,
    /// LaserDisc のアドレス表示 (CAV #123 / CLV 0:01:02)
    pub ld_label: String,
    /// 直前に再生したフィールドのドロップアウト数
    pub ld_dropouts: u32,
    /// CED の経路を通している
    pub ced: bool,
    /// CED の再生時間の表示 (分だけ。実機の LED と同じ)
    pub ced_label: String,
    /// 直前に再生したフィールドで、1 ライン前の信号に置き換えた割合 [%]
    pub ced_substituted: f32,
    /// 溝飛びの回数と、DAXI による補正の回数
    pub ced_skips: u32,
    pub ced_kicks: u32,
    /// MUSE の復号フレーム数 [フレーム/s] (処理が重いので入力より少ない)
    pub muse_fps: f32,
    /// MUSE を GPU で処理している
    pub muse_gpu: bool,
    /// キャプチャ圧縮の量子化スケールと直前フレームの符号量 [kbit]
    pub codec_q: Option<f32>,
    pub codec_kbit: Option<f32>,
    /// 取り込んだ信号のファイルの、同期と色のそろい具合 (信号のファイル以外なら None)
    pub signal: Option<Quality>,
    pub recording: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExportProgress {
    pub done: u64,
    pub total: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
}

/// 動画ファイルの再生状態。位置は実時間から求める (ffmpeg は -re で実時間に合わせて流す)
#[derive(Debug, Default)]
pub struct Playback {
    /// 動画の長さ [秒] (動画ファイル以外は None)
    pub duration: Option<f64>,
    /// 位置の基準 [秒]
    base: f64,
    /// 基準から進み始めた時刻 (None = 一時停止)
    since: Option<Instant>,
    /// 特殊再生中ならデッキの動作 (位置は走行系のモデルが `base` に書く)
    trick: Option<TapeMode>,
    /// トラッキングのずれ [トラック] と、自動補正の最中か
    tracking: (f32, bool),
}

impl Playback {
    /// 今の再生位置 [秒]
    pub fn position(&self) -> f64 {
        let t = match self.since {
            Some(s) => self.base + s.elapsed().as_secs_f64(),
            None => self.base,
        };
        self.duration.map_or(t, |d| t.clamp(0.0, d))
    }

    pub fn playing(&self) -> bool {
        self.since.is_some()
    }

    /// 動画ファイルを一時停止している
    pub fn paused(&self) -> bool {
        self.duration.is_some() && self.since.is_none() && self.trick.is_none()
    }

    /// デッキの動作 (一時停止はスチル)
    fn mode(&self) -> TapeMode {
        self.trick.unwrap_or(if self.paused() { TapeMode::Still } else { TapeMode::Play })
    }

    /// ここから再生すると、トラッキングを合わせ直すことになる (スチルからの再開では位相が保たれる)
    fn relocks(&self) -> bool {
        matches!(self.mode(), TapeMode::Cue | TapeMode::Review | TapeMode::Stop)
            || !self.playing() && self.duration.is_some_and(|d| self.position() >= d - 0.05)
    }

    fn pause(&mut self) {
        self.base = self.position();
        self.since = None;
        self.trick = None;
    }

    /// 再生中なら、位置の基準を今に取り直す (ffmpeg の起動待ちで動画が遅れないように、最初のフレームが届いたときに呼ぶ)
    fn reanchor(&mut self, t: f64) {
        if self.since.is_some() {
            self.base = t;
            self.since = Some(Instant::now());
        }
    }

    fn play_from(&mut self, t: f64) {
        self.base = t;
        self.since = Some(Instant::now());
        self.trick = None;
    }

    /// 入力を開き直した (ファイルなら頭から再生する)
    fn open(&mut self, duration: Option<f64>, play: bool) {
        self.duration = duration;
        self.base = 0.0;
        self.since = play.then(Instant::now);
        self.trick = None;
    }
}

/// 装填音が終わるのを待っている (画面は停止と同じ)
#[derive(Clone, Copy, Debug)]
struct Pending {
    until: Instant,
    /// 待った後の動作
    mode: TapeMode,
    /// 待ち始めたときに、トラッキングをずらした
    disturbed: bool,
}

/// 入っているカセットの状態。`tape` は動画を開くたびに変わる番号
fn mechanism(p: &Playback, tape: u32, pending: bool) -> DeckState {
    let mechanism = match p.mode() {
        _ if p.duration.is_none() => Mechanism::Empty,
        _ if pending => Mechanism::Loading,
        TapeMode::Play => Mechanism::Play,
        TapeMode::Cue => Mechanism::Cue,
        TapeMode::Review => Mechanism::Review,
        TapeMode::Still => Mechanism::Still,
        TapeMode::Stop => Mechanism::Stop,
    };
    DeckState { mechanism, tape, ..DeckState::EMPTY }
}

/// OSD のページを切り替える合図。動画以外の入力は、再生しているものとして扱う
fn osd_signals(p: &Playback, pending: bool, recording: bool, position: Option<f64>, audio: Option<[f32; 2]>) -> Signals {
    let transport = match p.mode() {
        _ if pending => OsdTransport::Loading,
        TapeMode::Play => OsdTransport::Play,
        TapeMode::Cue => OsdTransport::Cue,
        TapeMode::Review => OsdTransport::Review,
        TapeMode::Still => OsdTransport::Still,
        TapeMode::Stop => OsdTransport::Stop,
    };
    let now = chrono::Local::now().naive_local().and_utc().timestamp();
    Signals { transport, recording, tracking: p.tracking.1, position, duration: p.duration, audio, now: Some(now) }
}

/// 動作音に渡すデッキの状態。`velocity` は特殊再生中のテープの速さ
fn deck_state(state: DeckState, velocity: Option<f64>, tv: &Standard, track_shift: f32, gain: f32) -> DeckState {
    let motion = Motion {
        drum: state.mechanism.threaded(),
        velocity: velocity.map_or((state.mechanism == Mechanism::Play) as u8 as f32, |v| v as f32),
        drum_hz: tv.field_rate / 2.0,
        field_lines: tv.total_lines_per_field as f32,
        track_shift,
    };
    DeckState { motion, gain, ..state }
}

/// 再生位置の表示 (フロントエンドへ渡す)
#[derive(Clone, Debug, Serialize)]
pub struct PlaybackInfo {
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    /// デッキの動作 (一時停止はスチル)
    pub mode: TapeMode,
    /// トラッキングのずれ [トラック] (手動の調整を含む。アナログのテープを通さないときは 0)
    pub tracking: f32,
    /// トラッキングの自動補正中
    pub auto_tracking: bool,
}

pub struct Shared {
    pub params: Mutex<Params>,
    params_version: AtomicU64,
    pub frame: Mutex<FrameSlot>,
    pub stats: Mutex<Stats>,
    export_cancel: Mutex<Option<Arc<AtomicBool>>>,
    pub crt_info: Mutex<CrtInfo>,
    /// プレビュー画面の高さ [物理 px] (0 なら未設定)。CRT シェーダーはこの大きさで描くとマスクがきれいに出る
    pub viewport_height: AtomicU32,
    /// CRT シェーダーを読み直す
    pub crt_reload: AtomicBool,
    /// デッキのメニュー表示 (イマーシブモードの OSD)。再生出力の信号に重畳する
    menu: Mutex<Option<String>>,
    menu_version: AtomicU64,
    /// コンポジット信号を見ている表示 (オシロスコープ・生信号ビュー) のビット。0 でないときだけ信号を写す
    pub scope_active: std::sync::atomic::AtomicU32,
    /// 最近のフィールドのコンポジット信号 (オシロスコープ用)
    pub scope: Mutex<ScopeRing>,
    /// 動画ファイルの再生状態
    pub playback: Mutex<Playback>,
    /// モニター (スピーカー) の音量。録音・書き出しの音声には掛けない
    monitor_gain: AtomicU32,
    /// デッキの動作音
    pub deck_sound: Mutex<DeckSoundSettings>,
    /// 統計をまとめる間隔 [ms]。GUI の「更新間隔」に合わせる
    stats_interval_ms: AtomicU32,
    /// 鳴らしている音声のピーク (OSD のレベルメーター)
    pub(crate) audio_levels: AudioLevels,
    /// OSD のページの進行役 (どの経路でも同じものを使う)
    pub(crate) director: SharedDirector,
    /// NDI / Spout への送信
    pub outputs: Outputs,
    /// 開いている信号のファイルの読み方 (書き出しに使う)
    signal: Mutex<Option<SignalSpec>>,
}

impl Shared {
    /// パラメータを変えるたびに増える
    pub(crate) fn params_version(&self) -> u64 {
        self.params_version.load(Ordering::Acquire)
    }

    /// 動画ファイルの再生位置
    pub fn playback_info(&self) -> PlaybackInfo {
        let p = self.playback.lock().unwrap();
        PlaybackInfo {
            position: p.position(),
            duration: p.duration,
            paused: matches!(p.mode(), TapeMode::Still | TapeMode::Stop),
            mode: p.mode(),
            tracking: p.tracking.0,
            auto_tracking: p.tracking.1,
        }
    }

    /// モニター音量 (0..4 の倍率)
    pub fn monitor_volume(&self) -> f32 {
        f32::from_bits(self.monitor_gain.load(Ordering::Relaxed))
    }

    pub fn set_monitor_volume(&self, v: f32) {
        self.monitor_gain
            .store(v.clamp(0.0, 4.0).to_bits(), Ordering::Relaxed);
    }

    /// 統計をまとめる間隔 (0 を避ける)
    fn stats_interval(&self) -> Duration {
        Duration::from_millis(self.stats_interval_ms.load(Ordering::Relaxed).max(1) as u64)
    }

    pub fn set_stats_interval(&self, ms: u32) {
        self.stats_interval_ms
            .store(ms.clamp(20, 5000), Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub enum SourceSpec {
    Pattern,
    SmpteBars,
    EbuBars,
    Image(PathBuf),
    Stream(StreamSpec),
    /// 取り込んだ信号のファイル。`start` 秒から読む
    Signal { spec: Box<SignalSpec>, start: f64 },
}

impl SourceSpec {
    /// 再生位置のあるファイル (動画か信号) のパス
    fn file(&self) -> Option<&Path> {
        match self {
            Self::Stream(StreamSpec::File { path, .. }) => Some(path),
            Self::Signal { spec, .. } => Some(&spec.path),
            _ => None,
        }
    }

    fn signal(&self) -> Option<&SignalSpec> {
        if let Self::Signal { spec, .. } = self { Some(spec) } else { None }
    }

    /// 設定のうち、この入力で実際に使うもの
    fn effective(&self, p: Params) -> Params {
        self.signal().map_or(p.clone(), |s| p.for_signal(s.standard, s.through_tape))
    }
}

enum Cmd {
    Open(SourceSpec, std::sync::mpsc::Sender<Result<(), String>>),
    StartRecording(PathBuf, std::sync::mpsc::Sender<Result<(), String>>),
    StopRecording(std::sync::mpsc::Sender<Result<(), String>>),
    SetPaused(bool, std::sync::mpsc::Sender<Result<(), String>>),
    Seek(f64, std::sync::mpsc::Sender<Result<(), String>>),
    TapeMode(TapeMode, std::sync::mpsc::Sender<Result<(), String>>),
}

pub struct Engine {
    tx: Sender<Cmd>,
    pub shared: Arc<Shared>,
}

enum Source {
    Still(RgbFrame),
    YiqPattern(rarvs_composite::frame::YiqFrame),
    /// 画像ファイル (配置・パンはフィールドごとに `params.image` で決める)
    Image(Box<Still>),
    Stream(FrameStream),
    /// 一時停止中のシークで読んだ 1 フレーム (一時停止しているあいだ、描き直しのたびに出す)
    Frozen(RgbFrame),
    /// 取り込んだ信号のファイル
    Signal(Box<SignalStream>),
    /// 一時停止している信号のファイル
    HeldSignal(HeldSignal),
    /// 動画ファイルの特殊再生 (早送り・巻き戻し・スチル)
    Deck(Box<DeckRun>),
    /// 動画ファイルを停止している (デッキが作る一色の画面を出す)
    Stopped,
}

enum EngineInput<'a> {
    Rgb(&'a RgbFrame),
    Linear(&'a rarvs_ntsc::LinearFrame),
    Yiq(&'a rarvs_composite::frame::YiqFrame),
    Signal(&'a rarvs_composite::frame::Field),
}

impl EngineInput<'_> {
    /// 画像のまま扱う経路に渡す映像。信号を入力にしているあいだ、これらの経路は使わない ([`Params::for_signal`])
    fn rgb(&self) -> std::borrow::Cow<'_, RgbFrame> {
        use std::borrow::Cow;
        match self {
            Self::Rgb(f) => Cow::Borrowed(f),
            Self::Linear(f) => Cow::Owned(f.to_rgb()),
            Self::Yiq(f) => Cow::Owned(yiq_to_rgb(f)),
            Self::Signal(f) => {
                let (w, h) = f.std.image_size();
                Cow::Owned(RgbFrame::new(w, h))
            }
        }
    }
}

fn source_name(spec: &SourceSpec) -> String {
    match spec {
        SourceSpec::Pattern => "テストパターン".into(),
        SourceSpec::SmpteBars => "SMPTE カラーバー".into(),
        SourceSpec::EbuBars => "EBU カラーバー".into(),
        SourceSpec::Image(p) => format!(
            "画像: {}",
            p.file_name().unwrap_or_default().to_string_lossy()
        ),
        SourceSpec::Signal { spec, .. } => format!("信号: {}", signal::name(&spec.path)),
        SourceSpec::Stream(StreamSpec::Camera { device, .. }) => format!("カメラ: {device}"),
        SourceSpec::Stream(StreamSpec::Window { title, .. }) => format!("ウィンドウ: {title}"),
        SourceSpec::Stream(StreamSpec::Ndi { name, .. }) => format!("NDI: {name}"),
        SourceSpec::Stream(StreamSpec::Spout { name, .. }) => format!("Spout: {name}"),
        SourceSpec::Stream(StreamSpec::File { path, .. }) => {
            format!(
                "動画: {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )
        }
    }
}

/// 入力の音声を開く。ウィンドウならそのアプリの音声、動画ファイルならその音声を処理して鳴らす
/// (失敗しても映像は使う)
fn open_audio(spec: &SourceSpec, shared: &Arc<Shared>) -> Option<SourceAudio> {
    let r = match spec {
        #[cfg(windows)]
        SourceSpec::Stream(StreamSpec::Window {
            title,
            hwnd,
            capture_audio: true,
            monitor_audio,
            ..
        }) => crate::wgc::resolve_window(title, *hwnd).and_then(|h| {
            let input = LiveInput::Process(crate::wgc::window_pid(h));
            LiveAudio::start(input, *monitor_audio, shared.clone()).map(SourceAudio::Live)
        }),
        #[cfg(windows)]
        SourceSpec::Stream(StreamSpec::Ndi {
            name,
            capture_audio: true,
            monitor_audio,
            ..
        }) => LiveAudio::start(LiveInput::Ndi(name.clone()), *monitor_audio, shared.clone())
            .map(SourceAudio::Live),
        SourceSpec::Stream(StreamSpec::File {
            path,
            start,
            looped,
            ..
        }) => FileAudio::start(path.clone(), *start, *looped, true, shared.clone())
            .map(SourceAudio::File),
        _ => return None,
    };
    match r {
        Ok(a) => Some(a),
        Err(e) => {
            shared.stats.lock().unwrap().error = Some(e);
            None
        }
    }
}

/// 入力を開く。画像サイズ・フィールド周波数はテレビ方式 `tv` (MUSE ならそのフレーム) に合わせる
fn open_source(spec: &SourceSpec, tv: &'static Standard, muse: bool) -> Result<Source, String> {
    Ok(match spec {
        SourceSpec::Pattern => Source::Still(rarvs_composite::pattern::color_bars(tv)),
        // コンポジット信号で作るカラーバーは MUSE では使えないので RGB のカラーバーにする
        SourceSpec::SmpteBars | SourceSpec::EbuBars if muse => {
            Source::Still(rarvs_composite::pattern::color_bars(tv))
        }
        SourceSpec::SmpteBars => Source::YiqPattern(rarvs_composite::pattern::color_bar_signal(
            tv,
            rarvs_composite::pattern::ColorBarStandard::Smpte,
        )),
        SourceSpec::EbuBars => Source::YiqPattern(rarvs_composite::pattern::color_bar_signal(
            tv,
            rarvs_composite::pattern::ColorBarStandard::Ebu,
        )),
        SourceSpec::Image(p) => Source::Image(Box::new(Still::load(p)?)),
        SourceSpec::Stream(s) => {
            Source::Stream(FrameStream::open(s, true, video_format(tv, muse))?)
        }
        SourceSpec::Signal { spec, start } => Source::Signal(Box::new(SignalStream::open(spec, *start)?)),
    })
}

/// 動画ファイルの指定を `start` 秒から始めるようにしたもの (ファイル以外は None)
fn with_start(spec: &SourceSpec, start: f64) -> Option<SourceSpec> {
    match spec {
        SourceSpec::Stream(StreamSpec::File {
            path,
            looped,
            realtime,
            fit,
            ..
        }) => Some(SourceSpec::Stream(StreamSpec::File {
            path: path.clone(),
            looped: *looped,
            realtime: *realtime,
            start,
            fit: *fit,
        })),
        SourceSpec::Signal { spec, .. } => Some(SourceSpec::Signal { spec: spec.clone(), start }),
        _ => None,
    }
}

/// 帯の見た目を変えてから、入力を開き直すまでの待ち
const BARS_SETTLE: Duration = Duration::from_millis(250);

/// 開いている映像入力の配置 (画像・テストパターンなら None)
fn spec_fit(spec: &SourceSpec) -> Option<SourceParams> {
    match spec {
        SourceSpec::Stream(StreamSpec::Camera { fit, .. })
        | SourceSpec::Stream(StreamSpec::Window { fit, .. })
        | SourceSpec::Stream(StreamSpec::Ndi { fit, .. })
        | SourceSpec::Stream(StreamSpec::Spout { fit, .. })
        | SourceSpec::Stream(StreamSpec::File { fit, .. }) => Some(*fit),
        _ => None,
    }
}

/// 映像入力の配置だけを変えた指定 (映像以外はそのまま)
fn with_fit(spec: &SourceSpec, new_fit: SourceParams) -> SourceSpec {
    let mut spec = spec.clone();
    if let SourceSpec::Stream(
        StreamSpec::Camera { fit, .. }
        | StreamSpec::Window { fit, .. }
        | StreamSpec::Ndi { fit, .. }
        | StreamSpec::Spout { fit, .. }
        | StreamSpec::File { fit, .. },
    ) = &mut spec
    {
        *fit = new_fit;
    }
    spec
}

/// `start` 秒の絵を読んで、止めておく
fn peek(spec: &SourceSpec, start: f64, tv: &'static Standard, muse: bool) -> Result<Source, String> {
    match spec.signal() {
        Some(s) => HeldSignal::peek(s, start).map(Source::HeldSignal),
        None => peek_frame(spec, start, tv, muse).map(Source::Frozen),
    }
}

/// `start` 秒の最初の 1 フレームを読む (一時停止中のシークで表示するため)
fn peek_frame(
    spec: &SourceSpec,
    start: f64,
    tv: &'static Standard,
    muse: bool,
) -> Result<RgbFrame, String> {
    let at = with_start(spec, start).ok_or("動画ファイルを開いていません")?;
    let SourceSpec::Stream(s) = &at else {
        unreachable!()
    };
    let stream = FrameStream::open(s, false, video_format(tv, muse))?;
    stream
        .rx
        .recv_timeout(Duration::from_secs(5))
        .map(crate::ffmpeg::StreamFrame::into_rgb)
        .map_err(|_| "シーク先のフレームを読めません".to_string())
}

impl Engine {
    pub fn start() -> Self {
        let shared = Arc::new(Shared {
            params: Mutex::new(Params::default()),
            params_version: AtomicU64::new(1),
            frame: Mutex::new(FrameSlot {
                id: 0,
                bytes: Vec::new(),
            }),
            stats: Mutex::new(Stats::default()),
            export_cancel: Mutex::new(None),
            crt_info: Mutex::new(CrtInfo::default()),
            viewport_height: AtomicU32::new(0),
            crt_reload: AtomicBool::new(false),
            menu: Mutex::new(None),
            menu_version: AtomicU64::new(0),
            scope_active: std::sync::atomic::AtomicU32::new(0),
            scope: Mutex::new(ScopeRing::default()),
            playback: Mutex::new(Playback::default()),
            monitor_gain: AtomicU32::new(1.0f32.to_bits()),
            deck_sound: Mutex::default(),
            stats_interval_ms: AtomicU32::new(500),
            audio_levels: AudioLevels::default(),
            director: SharedDirector::default(),
            outputs: Outputs::default(),
            signal: Mutex::default(),
        });
        let (tx, rx) = channel();
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("vhs-engine".into())
            .spawn(move || run(sh, rx))
            .unwrap();
        Self { tx, shared }
    }

    fn call(&self, make: impl FnOnce(Sender<Result<(), String>>) -> Cmd) -> Result<(), String> {
        let (rtx, rrx) = channel();
        self.tx
            .send(make(rtx))
            .map_err(|_| "エンジンが停止しています".to_string())?;
        rrx.recv()
            .map_err(|_| "エンジンが停止しています".to_string())?
    }

    pub fn open(&self, spec: SourceSpec) -> Result<(), String> {
        self.call(|r| Cmd::Open(spec, r))
    }

    /// 動画ファイルの再生を一時停止する / 再開する
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.call(|r| Cmd::SetPaused(paused, r))
    }

    /// デッキの動作を切り替える。テープの経路を通していないとき、スチルと再生は普通の一時停止・再開になる
    pub fn set_tape_mode(&self, mode: TapeMode) -> Result<(), String> {
        self.call(|r| Cmd::TapeMode(mode, r))
    }

    /// 動画ファイルを `seconds` 秒へシークする
    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        self.call(|r| Cmd::Seek(seconds, r))
    }

    pub fn start_recording(&self, path: PathBuf) -> Result<(), String> {
        self.call(|r| Cmd::StartRecording(path, r))
    }

    pub fn stop_recording(&self) -> Result<(), String> {
        self.call(Cmd::StopRecording)
    }

    /// デッキのメニュー表示 (OSD マークアップ) を設定する。None で消す
    pub fn set_menu(&self, markup: Option<String>) {
        *self.shared.menu.lock().unwrap() = markup;
        self.shared.menu_version.fetch_add(1, Ordering::Release);
    }

    pub fn set_params(&self, p: Params) {
        *self.shared.params.lock().unwrap() = p;
        self.shared.params_version.fetch_add(1, Ordering::Release);
    }

    /// 動画ファイルを最初から最後まで (実時間より速く) 処理して書き出す
    pub fn start_export(
        &self,
        app: AppHandle,
        input: PathBuf,
        output: PathBuf,
    ) -> Result<(), String> {
        let mut guard = self.shared.export_cancel.lock().unwrap();
        if guard.is_some() {
            return Err("書き出し中です".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *guard = Some(cancel.clone());
        let params = self.shared.params.lock().unwrap().clone();
        let deck = *self.shared.deck_sound.lock().unwrap();
        let signal = self.shared.signal.lock().unwrap().clone().filter(|s| s.path == input);
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name("vhs-export".into())
            .spawn(move || {
                let r = match signal {
                    Some(s) => {
                        let total = signal::duration(&s).map(|d| (d * s.standard.spec().field_rate as f64) as u64);
                        export_signal(&s, &output, params, &cancel, |done| emit_progress(&app, done, total))
                    }
                    None => export(&app, &input, &output, params, deck, &cancel),
                };
                let _ = app.emit(
                    "export-progress",
                    ExportProgress {
                        done: 0,
                        total: None,
                        finished: true,
                        error: r.err(),
                    },
                );
                *shared.export_cancel.lock().unwrap() = None;
            })
            .unwrap();
        Ok(())
    }

    pub fn cancel_export(&self) {
        if let Some(c) = self.shared.export_cancel.lock().unwrap().as_ref() {
            c.store(true, Ordering::Relaxed);
        }
    }
}

/// 書き出し後に消す一時ファイル
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn export(
    app: &AppHandle,
    input: &Path,
    output: &Path,
    params: Params,
    deck: DeckSoundSettings,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let tv = params.tv();
    // ハイビジョン (MUSE / W-VHS) の経路
    let muse = params.hd();
    let fmt = video_format(tv, muse);
    let total = probe_duration(input).map(|d| (d * fmt.rate.0 as f64 / fmt.rate.1 as f64) as u64);

    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    // MUSE で拡張子が .u16 なら MUSE 信号を museld の muse-16 形式で書き出す
    if params.muse.enabled && ext.as_deref() == Some("u16") {
        return export_muse_signal(app, input, output, params, total, cancel);
    }
    if muse && ext.as_deref().and_then(SampleFormat::from_name).is_some() {
        return Err("MUSE / W-VHS ではコンポジット信号の raw 書き出しはできません (MUSE なら .u16 で MUSE 信号を書き出せます)".into());
    }
    // 拡張子が .s8 / .u8 / .s16 ならコンポジット信号を DAC 用の raw サンプル列で書き出す
    if let Some(format) = output
        .extension()
        .and_then(|e| e.to_str())
        .and_then(SampleFormat::from_name)
    {
        return export_raw(app, input, output, params, format, total, cancel);
    }

    let deck = DeckExport::new(deck, &params, fmt.rate);
    let sound = export_sound(input, &params, fmt.rate, total, deck.as_ref(), cancel)?;
    let audio = sound.track(input, &params);

    let stream = FrameStream::open(
        &StreamSpec::File {
            path: input.to_path_buf(),
            looped: false,
            realtime: false,
            start: 0.0,
            fit: params.source.effective(),
        },
        false,
        fmt,
    )?;
    if muse {
        return export_muse(app, stream, output, audio, sound.envelope.as_ref(), params, total, cancel);
    }
    if params.ld.enabled {
        return export_ld(stream, output, audio, sound.envelope.as_ref(), params, cancel, |done| emit_progress(app, done, total));
    }
    if params.ced.enabled {
        return export_ced(stream, output, audio, sound.envelope.as_ref(), params, cancel, |done| emit_progress(app, done, total));
    }
    if params.dvd.enabled {
        return export_dvd(app, stream, output, audio, sound.envelope.as_ref(), params, total, cancel);
    }
    if params.vcd.enabled {
        return export_vcd(app, stream, output, audio, sound.envelope.as_ref(), params, total, cancel);
    }
    let lead = deck.map_or(0, |d| d.lead);
    let total = total.map(|t| t + lead);
    export_tape(stream, output, audio, sound.envelope.as_ref(), lead, params, fmt, cancel, |done| emit_progress(app, done, total))
}

/// 書き出しに入れるデッキの動作音
struct DeckExport {
    track: DeckTrack,
    /// 動画の前に置く、カセットの挿入と装填のフィールド数 (停止の画面を出す)
    lead: u64,
}

impl DeckExport {
    /// 動作音を入れないときは None
    fn new(s: DeckSoundSettings, params: &Params, rate: (u32, u32)) -> Option<Self> {
        if !(s.enabled && s.record && s.volume > 0.0 && deck::available(params)) {
            return None;
        }
        let state = |m| {
            let state = DeckState { mechanism: m, tape: (m != Mechanism::Empty) as u32, ..DeckState::EMPTY };
            let state = deck_state(state, None, params.tv(), params.deck.tape_speed.alignment(), s.volume);
            DeckState { low_pass: s.low_pass, ..state }
        };
        let (empty, loading) = (state(Mechanism::Empty), state(Mechanism::Loading));
        let mut track = DeckTrack::default();
        let mut lead = 0;
        if s.export_insert {
            lead = (seconds_to_settle(&empty, &loading) as f64 * rate.0 as f64 / rate.1 as f64).ceil() as u64;
            track.push(0, empty);
            track.push(0, loading);
        }
        track.push(audio_samples(lead, rate), state(Mechanism::Play));
        Some(Self { track, lead })
    }
}

/// 書き出しに使う、処理し終えた音声
struct ExportSound {
    /// 一時 WAV。None なら `processed` でない限り元の音声を使う
    file: Option<TempFile>,
    /// 音声の処理をした (音声がなければ無音)
    processed: bool,
    /// 音声のレベルメーターに出す、フィールドごとのピーク
    envelope: Option<Envelope>,
}

impl ExportSound {
    fn track<'a>(&'a self, input: &'a Path, params: &Params) -> Option<AudioTrack<'a>> {
        let path = match &self.file {
            Some(t) => &t.0,
            None if self.processed => return None,
            // 音声処理を切っているときは元の音声をそのまま使う
            None => input,
        };
        Some(AudioTrack { path, kbps: params.audio.codec_kbps, mono: params.audio.enabled && params.audio.mono })
    }
}

/// 音声は先に全部処理して一時 WAV にする (映像より桁違いに軽い)。`total` は動画のフィールド数
fn export_sound(
    input: &Path,
    params: &Params,
    rate: (u32, u32),
    total: Option<u64>,
    deck: Option<&DeckExport>,
    cancel: &AtomicBool,
) -> Result<ExportSound, String> {
    // 音声のレベルメーターを出すときは、フィールドごとのピークも控える
    let metered = params.osd.shows_audio();
    let mut sound = ExportSound { file: None, processed: params.audio.enabled, envelope: None };
    if params.audio.enabled || metered || deck.is_some() {
        let tmp = TempFile(temp_path("audio", "wav"));
        let mut proc =
            params.audio.enabled.then(|| AudioProcessor::new(&params.audio, &params.audio_env(), AUDIO_RATE));
        let latency = proc.as_ref().map_or(0, AudioProcessor::latency);
        let mut env = Envelope::new(AUDIO_RATE, rate.0 as f64 / rate.1 as f64, latency);
        let found = process_audio(input, &tmp.0, latency, cancel, |buf| {
            if let Some(p) = &mut proc {
                p.process(buf);
            }
            if metered {
                env.push(buf);
            }
        })?;
        if found {
            sound.envelope = metered.then_some(env);
            sound.file = (params.audio.enabled || deck.is_some()).then_some(tmp);
        }
    }
    if let Some(d) = deck {
        let total = total.ok_or("動画の長さが分からないので、デッキの動作音を入れて書き出せません")?;
        let mixed = TempFile(temp_path("audio_mix", "wav"));
        // 長さの見積もりが映像より短いと終わりが切れるので、1 秒の余裕を持たせる (余りは映像に合わせて切られる)
        let len = audio_samples(d.lead + total, rate) + AUDIO_RATE as u64;
        let tape = sound.file.as_ref().map(|t| t.0.as_path());
        d.track.mix(tape, audio_samples(d.lead, rate), len, &mixed.0, cancel)?;
        sound.file = Some(mixed);
    }
    Ok(sound)
}

/// 4:3 の映像を、最終画面の縦横比とブラウン管を通して動画ファイルに書く
struct ScreenSink {
    rec: Recorder,
    crt: Crt,
    square: bool,
    crt_params: rarvs_ntsc::params::CrtParams,
    output_params: rarvs_ntsc::params::OutputParams,
    aspect_rgba: RgbaFrame,
}

impl ScreenSink {
    fn start(output: &Path, audio: Option<AudioTrack<'_>>, fmt: VideoFormat, params: &Params) -> Result<Self, String> {
        let out_fmt = output_format(fmt, aspect::FOUR_THREE, params);
        let mut crt = Crt::new(false);
        let square = crt.prepare(&params.crt)?.then(|| Crt::output_size(params.crt.height, out_fmt.aspect));
        Ok(Self {
            rec: Recorder::start(output, audio, out_fmt, square)?,
            crt,
            square: square.is_some(),
            crt_params: params.crt.clone(),
            output_params: params.output.clone(),
            aspect_rgba: RgbaFrame::new(0, 0),
        })
    }

    fn push(&mut self, out: &RgbaFrame) -> Result<(), String> {
        let conv = aspect::convert(out, aspect::FOUR_THREE, self.output_params.screen(), &mut self.aspect_rgba);
        let out = conv.frame(out, &self.aspect_rgba);
        let data = match self.crt.process(&self.crt_params, out, self.crt_params.height, conv.aspect) {
            Some((_, _, px)) => px,
            None if self.square => {
                return Err(self.crt.info().error.clone().unwrap_or_else(|| "CRT シェーダーが使えません".into()));
            }
            None => &out.data,
        };
        if self.rec.push(data) { Ok(()) } else { Err("エンコーダへの書き込みに失敗しました".into()) }
    }
}

/// VHS / コンポジットの経路で全フィールドを処理して動画に書き出す。
/// `lead` フィールドのあいだ停止の画面を出してから、動画を始める
#[allow(clippy::too_many_arguments)]
fn export_tape(
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack<'_>>,
    envelope: Option<&Envelope>,
    lead: u64,
    params: Params,
    fmt: VideoFormat,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let mut sink = ScreenSink::start(output, audio, fmt, &params)?;
    let mut blank = RgbFrame::new(fmt.size.0, fmt.size.1);
    let color = standby_color(&params);
    blank.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&color));
    let mut pipeline = Pipeline::new(params);
    let mut done = 0u64;
    let mut frames = stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb);
    loop {
        let read = if done < lead { None } else { frames.next() };
        let frame = match &read {
            Some(f) => f,
            None if done < lead => &blank,
            None => break,
        };
        if cancel.load(Ordering::Relaxed) {
            drop(sink);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        if lead > 0 {
            // タイムコードは動画の頭から数える
            pipeline.set_timecode(Some(done.saturating_sub(lead) / 2));
        }
        // 装填音のあいだは、テープがまだ動いていない
        pipeline.director().lock().unwrap().signals.transport = if done < lead { OsdTransport::Loading } else { OsdTransport::Play };
        pipeline.set_audio_levels(envelope.map(|e| if done < lead { [0.0; 2] } else { e.get(done - lead) }));
        sink.push(pipeline.process_field(frame))?;
        done += 1;
        if done % 30 == 0 {
            progress(done);
        }
    }
    drop(frames);
    drop(stream);
    sink.rec.finish()
}

/// 取り込んだ信号のファイルを最後まで処理して、動画か raw の信号に書き出す (音声はない)
fn export_signal(
    spec: &SignalSpec,
    output: &Path,
    params: Params,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    use std::io::Write;
    if output == spec.path {
        return Err("読み込んでいるファイルには書き出せません".into());
    }
    let params = params.for_signal(spec.standard, spec.through_tape);
    let mut reader = signal::open(spec, 0.0)?;
    let mut done = 0u64;
    let mut run = |pipeline: &mut Pipeline, sink: &mut dyn FnMut(&Pipeline) -> Result<(), String>| {
        while let Some(d) = reader.next_field()? {
            if cancel.load(Ordering::Relaxed) {
                return Err("キャンセルしました".to_string());
            }
            if (pipeline.field_index() & 1) as u8 != d.field.parity {
                pipeline.skip_field();
            }
            pipeline.set_timecode(Some((d.time * spec.standard.spec().field_rate as f64 / 2.0) as u64));
            pipeline.process_signal(&d.field);
            sink(pipeline)?;
            done += 1;
            if done.is_multiple_of(30) {
                progress(done);
            }
        }
        Ok(())
    };
    let format = output.extension().and_then(|e| e.to_str()).and_then(SampleFormat::from_name);
    let result = if let Some(format) = format {
        let mut pipeline = Pipeline::new(params);
        let mut writer = raw_writer(pipeline.standard(), output, format)?;
        run(&mut pipeline, &mut |p| {
            writer.write_field(p.composite()).map_err(|e| format!("書き込みに失敗しました: {e}"))
        })
        .and_then(|()| writer.flush().map_err(|e| e.to_string()))
        .and_then(|()| writer.into_inner().flush().map_err(|e| e.to_string()))
    } else {
        let mut sink = ScreenSink::start(output, None, video_format(params.tv(), false), &params)?;
        let mut pipeline = Pipeline::new(params);
        run(&mut pipeline, &mut |p| sink.push(p.output())).and_then(|()| sink.rec.finish())
    };
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

/// Video CD の経路で全フィールドを処理して動画に書き出す。
fn export_vcd(
    app: &AppHandle,
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack>,
    envelope: Option<&Envelope>,
    params: Params,
    total: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let tv = params.tv();
    let out_fmt = output_format(VideoFormat::of(tv), aspect::FOUR_THREE, &params);
    let mut crt = Crt::new(false);
    let square = if crt.prepare(&params.crt)? {
        Some(Crt::output_size(params.crt.height, out_fmt.aspect))
    } else {
        None
    };
    let rec = Recorder::start(output, audio, out_fmt, square)?;
    let crt_params = params.crt.clone();
    let (w, h) = tv.image_size();
    let fmt = VcdFormat {
        active_width: w,
        frame_lines: h,
        field_rate_num: if tv.is_pal() { 50 } else { 60_000 },
        field_rate_den: if tv.is_pal() { 1 } else { 1001 },
        pal: tv.is_pal(),
    };
    let mut sim = VcdSim::new(fmt);
    let mut rgba = RgbaFrame::new(w, h);
    let mut aspect_rgba = RgbaFrame::new(0, 0);
    let mut input = rarvs_ntsc::VideoFrame::new(w, h);
    let mut osd = RouteOsd::default();
    let screen = sd_screen(tv, source_aspect(&params));
    let mut n = 0u64;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(rec);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        rgb_to_video(&frame, &mut input);
        osd.begin(&params, screen, screen, None, envelope.map(|e| e.get(n)));
        osd.burn_input(&mut input);
        let parity = (n & 1) as u8;
        let frame_no = n / 2;
        n += 1;
        let out = sim.process(&input, parity, frame_no, &params.vcd, params.seed);
        video_to_rgba(out, &mut rgba);
        osd.burn_output(&mut rgba.data);
        let conv = aspect::convert(
            &rgba,
            aspect::FOUR_THREE,
            params.output.screen(),
            &mut aspect_rgba,
        );
        let out = conv.frame(&rgba, &aspect_rgba);
        let data = match crt.process(&crt_params, out, crt_params.height, conv.aspect) {
            Some((_, _, px)) => px,
            None if square.is_some() => {
                return Err(crt
                    .info()
                    .error
                    .clone()
                    .unwrap_or_else(|| "CRT シェーダーが使えません".into()));
            }
            None => &out.data,
        };
        if !rec.push(data) {
            return Err("エンコーダへの書き込みに失敗しました".into());
        }
        if n % 30 == 0 {
            let _ = app.emit(
                "export-progress",
                ExportProgress {
                    done: n,
                    total,
                    finished: false,
                    error: None,
                },
            );
        }
    }
    drop(stream);
    rec.finish()
}

/// LaserDisc の経路で全フィールドを処理して動画に書き出す。
fn export_ld(
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack>,
    envelope: Option<&Envelope>,
    params: Params,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let tv = params.tv();
    let mut sim = LdSim::new(ld_format(tv));
    sim.set_decoder_params(&params.decoder);
    sim.set_cable_params(&params.cable);
    let mut display = LdTimecode::new(tv);
    export_disc(stream, output, audio, envelope, &params, cancel, progress, |input, parity, frame, out| {
        let played = sim.process_with(input, parity, frame, &params.ld, params.seed, |f| display.overlay(f, &params));
        video_to_rgba(played, out)
    })
}

/// CED の経路で全フィールドを処理して動画に書き出す。
fn export_ced(
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack>,
    envelope: Option<&Envelope>,
    params: Params,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let mut sim = CedSim::new(ced_format(params.tv()));
    sim.set_decoder_params(&params.decoder);
    sim.set_cable_params(&params.cable);
    export_disc(stream, output, audio, envelope, &params, cancel, progress, |input, parity, frame, out| {
        video_to_rgba(sim.process(input, parity, frame, &params.ced, params.seed), out)
    })
}

fn ld_format(tv: &rarvs_ntsc::Standard) -> LdFormat {
    let (active_width, frame_lines) = tv.image_size();
    LdFormat {
        active_width,
        frame_lines,
        field_rate_num: if tv.is_pal() { 50 } else { 60_000 },
        field_rate_den: if tv.is_pal() { 1 } else { 1001 },
        pal: tv.is_pal(),
    }
}

fn ced_format(tv: &rarvs_ntsc::Standard) -> CedFormat {
    if tv.is_pal() { CedFormat::pal() } else { CedFormat::ntsc() }
}

/// 1 フィールドずつ再生するディスク (LaserDisc・CED) を動画に書き出す。
/// `play` は (入力, フィールドの偶奇, フレーム番号) から出力の画を作る。
fn export_disc(
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack>,
    envelope: Option<&Envelope>,
    params: &Params,
    cancel: &AtomicBool,
    progress: impl Fn(u64),
    mut play: impl FnMut(&rarvs_ntsc::VideoFrame, u8, u64, &mut RgbaFrame),
) -> Result<(), String> {
    let tv = params.tv();
    let out_fmt = output_format(VideoFormat::of(tv), aspect::FOUR_THREE, params);
    let mut crt = Crt::new(false);
    let square = if crt.prepare(&params.crt)? {
        Some(Crt::output_size(params.crt.height, out_fmt.aspect))
    } else {
        None
    };
    let rec = Recorder::start(output, audio, out_fmt, square)?;
    let crt_params = params.crt.clone();
    let (w, h) = tv.image_size();
    let mut rgba = RgbaFrame::new(w, h);
    let mut aspect_rgba = RgbaFrame::new(0, 0);
    let mut input = rarvs_ntsc::VideoFrame::new(w, h);
    let mut osd = RouteOsd::default();
    let screen = sd_screen(tv, source_aspect(params));
    let mut n = 0u64;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(rec);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        rgb_to_video(&frame, &mut input);
        osd.begin(params, screen, screen, None, envelope.map(|e| e.get(n)));
        osd.burn_input(&mut input);
        let parity = (n & 1) as u8;
        let frame_no = n / 2;
        n += 1;
        play(&input, parity, frame_no, &mut rgba);
        osd.burn_output(&mut rgba.data);
        let conv = aspect::convert(
            &rgba,
            aspect::FOUR_THREE,
            params.output.screen(),
            &mut aspect_rgba,
        );
        let out = conv.frame(&rgba, &aspect_rgba);
        let data = match crt.process(&crt_params, out, crt_params.height, conv.aspect) {
            Some((_, _, px)) => px,
            None if square.is_some() => {
                return Err(crt
                    .info()
                    .error
                    .clone()
                    .unwrap_or_else(|| "CRT シェーダーが使えません".into()));
            }
            None => &out.data,
        };
        if !rec.push(data) {
            return Err("エンコーダへの書き込みに失敗しました".into());
        }
        if n % 30 == 0 {
            progress(n);
        }
    }
    drop(stream);
    rec.finish()
}

/// コンポジット信号を raw サンプル列 (FL2000 + osmo-fl2k などの DAC 用) で書き出す。
/// 8 bit は 4fsc の 2 倍 (NTSC 28.64 MS/s) にアップサンプルし、16 bit は 4fsc のまま。
/// 設定 (サンプルレート・レベル) は同じ名前の .txt に書く。音声は含まない
/// DVD-Video の GPU ホスト (画素処理だけを GPU で行う)。初回だけアダプタを開く
fn dvd_gpu() -> Option<&'static rarvs_composite::GpuContext> {
    static GPU: OnceLock<Option<rarvs_composite::GpuContext>> = OnceLock::new();
    GPU.get_or_init(|| rarvs_composite::GpuContext::new().ok())
        .as_ref()
}

/// DVD-Video の経路で全フィールドを処理して動画に書き出す。
fn export_dvd(
    app: &AppHandle,
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack>,
    envelope: Option<&Envelope>,
    params: Params,
    total: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let tv = params.tv();
    let out_fmt = output_format(VideoFormat::of(tv), params.dvd.aspect.ratio(), &params);
    let mut crt = Crt::new(false);
    let square = if crt.prepare(&params.crt)? {
        Some(Crt::output_size(params.crt.height, out_fmt.aspect))
    } else {
        None
    };
    let rec = Recorder::start(output, audio, out_fmt, square)?;
    let crt_params = params.crt.clone();
    let (w, h) = tv.image_size();
    let fmt = DvdFormat {
        active_width: w,
        frame_lines: h,
        field_rate: tv.field_rate,
        pal: tv.is_pal(),
    };
    let mut sim = DvdSim::new(fmt);
    if params.dvd.gpu
        && let Some(gpu) = dvd_gpu()
    {
        sim = sim.with_gpu(gpu);
    }
    sim.set_decoder_params(&params.decoder);
    sim.set_cable_params(&params.cable);
    let mut rgba = RgbaFrame::new(w, h);
    let mut aspect_rgba = RgbaFrame::new(0, 0);
    let mut input = rarvs_ntsc::VideoFrame::new(w, h);
    let mut osd = RouteOsd::default();
    let screen = sd_screen(tv, source_aspect(&params));
    let mut n = 0u64;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(rec);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        rgb_to_video(&frame, &mut input);
        osd.begin(&params, screen, screen, None, envelope.map(|e| e.get(n)));
        osd.burn_input(&mut input);
        let parity = (n & 1) as u8;
        let frame_no = n / 2;
        n += 1;
        let out = sim.process(
            &input,
            parity,
            frame_no,
            &params.dvd,
            params.seed,
            params.dvd.output,
        );
        video_to_rgba(out, &mut rgba);
        osd.burn_output(&mut rgba.data);
        let conv = aspect::convert(
            &rgba,
            params.dvd.aspect.ratio(),
            params.output.screen(),
            &mut aspect_rgba,
        );
        let out = conv.frame(&rgba, &aspect_rgba);
        let data = match crt.process(&crt_params, out, crt_params.height, conv.aspect) {
            Some((_, _, px)) => px,
            None if square.is_some() => {
                return Err(crt
                    .info()
                    .error
                    .clone()
                    .unwrap_or_else(|| "CRT シェーダーが使えません".into()));
            }
            None => &out.data,
        };
        if !rec.push(data) {
            return Err("エンコーダへの書き込みに失敗しました".into());
        }
        if n % 30 == 0 {
            let _ = app.emit(
                "export-progress",
                ExportProgress {
                    done: n,
                    total,
                    finished: false,
                    error: None,
                },
            );
        }
    }
    drop(stream);
    rec.finish()
}

type RawFile = RawWriter<std::io::BufWriter<std::fs::File>>;

/// raw の信号のファイルを作る。隣に、読み方を書いた .txt も置く
fn raw_writer(tv: &'static Standard, output: &Path, format: SampleFormat) -> Result<RawFile, String> {
    let upsample = if format == SampleFormat::S16Le { 1 } else { 2 };
    let opts = RawOptions::new(tv, format, upsample);
    let file = std::fs::File::create(output).map_err(|e| format!("{}: {e}", output.display()))?;
    let writer = RawWriter::new(
        std::io::BufWriter::with_capacity(1 << 22, file),
        tv,
        opts,
        RawChannel::Composite,
    );
    let rate = writer.sample_rate();
    let info = format!(
        "{}play: fl2k_file -s {} \"{}\"\n",
        describe(tv, &opts, rate),
        rate.round() as u64,
        output.display()
    );
    std::fs::write(output.with_extension("txt"), &info).map_err(|e| e.to_string())?;
    Ok(writer)
}

fn export_raw(
    app: &AppHandle,
    input: &Path,
    output: &Path,
    params: Params,
    format: SampleFormat,
    total: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    use std::io::Write;
    if params.dvd.enabled || params.vcd.enabled || params.ld.enabled || params.ced.enabled {
        return Err(
            "DVD-Video / Video CD / LaserDisc / CED では raw コンポジット出力に対応していません".into(),
        );
    }
    if !params.encoder.enabled {
        return Err("エンコーダが無効なのでコンポジット信号がありません".into());
    }
    let tv = params.tv();
    let mut writer = raw_writer(tv, output, format)?;
    let stream = FrameStream::open(
        &StreamSpec::File {
            path: input.to_path_buf(),
            looped: false,
            realtime: false,
            start: 0.0,
            fit: params.source.effective(),
        },
        false,
        VideoFormat::of(tv),
    )?;
    let mut pipeline = Pipeline::new(params);
    let mut done = 0u64;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        pipeline.process_field(&frame);
        writer
            .write_field(pipeline.composite())
            .map_err(|e| format!("書き込みに失敗しました: {e}"))?;
        done += 1;
        if done % 30 == 0 {
            let _ = app.emit(
                "export-progress",
                ExportProgress {
                    done,
                    total,
                    finished: false,
                    error: None,
                },
            );
        }
    }
    writer.flush().map_err(|e| e.to_string())?;
    writer.into_inner().flush().map_err(|e| e.to_string())
}

fn emit_progress(app: &AppHandle, done: u64, total: Option<u64>) {
    let _ = app.emit(
        "export-progress",
        ExportProgress {
            done,
            total,
            finished: false,
            error: None,
        },
    );
}

/// ハイビジョン (MUSE / W-VHS) の経路で全フレームを処理して動画に書き出す (CRT シェーダーは掛けない)
fn export_muse(
    app: &AppHandle,
    stream: FrameStream,
    output: &Path,
    audio: Option<AudioTrack<'_>>,
    envelope: Option<&Envelope>,
    params: Params,
    total: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (mw, mh) = crate::muse::FORMAT.size;
    let out_fmt = output_format(crate::muse::FORMAT, aspect::SIXTEEN_NINE, &params);
    let rec = Recorder::start(output, audio, out_fmt, None)?;
    let mut chain = HdChain::new(params.seed);
    let mut adjust = InputAdjust::default();
    let mut rgba = Vec::new();
    let mut aspect_rgba = RgbaFrame::new(0, 0);
    let mut osd = RouteOsd::default();
    let mut n = 0u64;
    let mut push = |chain: &mut HdChain, frame: &RgbFrame| -> Result<(), String> {
        osd.begin(&params, hd_screen((frame.width, frame.height)), hd_screen((mw, mh)), None, envelope.map(|e| e.get(n)));
        n += 1;
        let mut input = adjust_hd_input(&mut adjust, MuseIn::Rgb(frame), &params.input);
        osd.burn_hd_input(&mut input);
        if chain.process(input.as_in(), &params.muse, &params.wvhs) {
            chain.read_rgba(&mut rgba);
            osd.burn_output(&mut rgba);
            let conv = aspect::convert_raw(
                &rgba,
                mw,
                mh,
                aspect::SIXTEEN_NINE,
                params.output.screen(),
                &mut aspect_rgba,
            );
            let data = if conv.converted {
                &aspect_rgba.data
            } else {
                &rgba
            };
            if !rec.push(data) {
                return Err("エンコーダへの書き込みに失敗しました".into());
            }
        }
        Ok(())
    };
    let mut done = 0u64;
    let mut last = None;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(push);
            drop(rec);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        push(&mut chain, &frame)?;
        last = Some(frame);
        done += 1;
        if done % 10 == 0 {
            emit_progress(app, done, total);
        }
    }
    drop(stream);
    // MUSE のエンコーダの先読みで 1 フレーム遅れるので、最後のフレームをもう一度入れて押し出す
    if let Some(frame) = last.filter(|_| chain.delayed()) {
        push(&mut chain, &frame)?;
    }
    drop(push);
    rec.finish()
}

/// MUSE 信号を museld の `muse-16` 形式 (u16 LE、1 フレーム 1125 ライン × 480 サンプル) で書き出す
fn export_muse_signal(
    app: &AppHandle,
    input: &Path,
    output: &Path,
    params: Params,
    total: Option<u64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    use std::io::Write;
    let stream = FrameStream::open(
        &StreamSpec::File {
            path: input.to_path_buf(),
            looped: false,
            realtime: false,
            start: 0.0,
            fit: params.source.effective(),
        },
        false,
        crate::muse::FORMAT,
    )?;
    let file = std::fs::File::create(output).map_err(|e| format!("{}: {e}", output.display()))?;
    let mut w = std::io::BufWriter::with_capacity(1 << 22, file);
    let fmt = rarvs_muse::signal::U16Format::default();
    let mut chain = MuseChain::new(&params.muse, params.seed);
    let mut adjust = InputAdjust::default();
    let mut osd = RouteOsd::default();
    // 1 フレーム通し、エンコードしたフレームができていれば信号を書く
    let mut step = |chain: &mut MuseChain,
                adjust: &mut InputAdjust,
                frame: &RgbFrame,
                w: &mut std::io::BufWriter<std::fs::File>| {
        let mut input = adjust_hd_input(adjust, MuseIn::Rgb(frame), &params.input);
        let screen = hd_screen((frame.width, frame.height));
        osd.begin(&params, screen, screen, None, None);
        osd.burn_hd_input(&mut input);
        if !chain.process(input.as_in(), &params.muse) {
            return Ok(());
        }
        match chain.last_signal() {
            Some(f) => fmt
                .write_frame(&f, w)
                .map_err(|e| format!("書き込みに失敗しました: {e}")),
            None => Ok(()),
        }
    };
    let mut done = 0u64;
    let mut last = None;
    for frame in stream.rx.iter().map(crate::ffmpeg::StreamFrame::into_rgb) {
        if cancel.load(Ordering::Relaxed) {
            drop(w);
            let _ = std::fs::remove_file(output);
            return Err("キャンセルしました".into());
        }
        step(&mut chain, &mut adjust, &frame, &mut w)?;
        last = Some(frame);
        done += 1;
        if done % 10 == 0 {
            emit_progress(app, done, total);
        }
    }
    drop(stream);
    if let Some(frame) = last {
        step(&mut chain, &mut adjust, &frame, &mut w)?;
    }
    w.flush().map_err(|e| e.to_string())
}

/// 音声付きの録画は途中で音声を継ぎ足せないので終える
fn finish_mux_recording(recorder: &mut Option<Recording>, shared: &Shared) {
    if recorder.as_ref().is_some_and(Recording::has_audio) {
        let r = recorder.take().unwrap().finish();
        let mut st = shared.stats.lock().unwrap();
        st.recording = None;
        st.error = Some(match r {
            Ok(()) => "入力が変わったため録画を停止しました".into(),
            Err(e) => e,
        });
    }
}

/// 音声の取り込みを止める。音声付きで録画中なら録画も終える
fn stop_audio(audio: &mut Option<SourceAudio>, recorder: &mut Option<Recording>, shared: &Shared) {
    if audio.is_none() {
        return;
    }
    finish_mux_recording(recorder, shared);
    *audio = None;
}

/// 音声を一時停止する。出力デバイスと ffmpeg は開いたまま残す
/// (再開のたびに開き直すと、ドライバによっては開き直しに失敗して無音のまま戻らない)
fn pause_audio(
    audio: &mut Option<SourceAudio>,
    recorder: &mut Option<Recording>,
    shared: &Shared,
) {
    finish_mux_recording(recorder, shared);
    if let Some(SourceAudio::File(a)) = audio.as_ref() {
        a.set_paused(true);
    }
}

/// 停止中の画面の色 (ブルーバックか黒)
fn standby_color(p: &Params) -> [u8; 3] {
    if p.deck.blue_back { [16, 24, 192] } else { [0; 3] }
}

/// 動画ファイルの音声を切る (無音のまま流し続ける)
fn mute_audio(audio: Option<&SourceAudio>) {
    if let Some(SourceAudio::File(a)) = audio {
        a.set_muted(true);
    }
}

/// 巻き戻しの出だしのために残しておく、出し終えたフレームの数 (約 1 秒)
const HISTORY_FRAMES: usize = 64;

/// 動画ファイルを `t` 秒から普通に再生する (一時停止・特殊再生からの再開)
fn start_playback(
    spec: &SourceSpec,
    t: f64,
    tv: &'static Standard,
    muse: bool,
    audio: &mut Option<SourceAudio>,
    shared: &Arc<Shared>,
) -> Result<Source, String> {
    let at_spec = with_start(spec, t).ok_or("動画ファイルを開いていません")?;
    let source = open_source(&at_spec, tv, muse)?;
    // 音声は開いたまま、指定位置から読み直して再開する
    let reuse = match audio.as_ref() {
        Some(SourceAudio::File(a)) if a.alive() => {
            a.resume(t);
            true
        }
        _ => false,
    };
    if !reuse {
        *audio = open_audio(&at_spec, shared);
    }
    shared.playback.lock().unwrap().play_from(t);
    Ok(source)
}

/// 再生中の信号のファイルを、今の絵で止める。まだ 1 フィールドも出していなければ、`at` 秒の絵を読む
fn hold_signal(source: &mut Source, spec: &SourceSpec, at: f64) -> bool {
    let Source::Signal(s) = source else { return false };
    let held = if s.shown() { Some(s.hold()) } else { spec.signal().and_then(|s| HeldSignal::peek(s, at).ok()) };
    match held {
        Some(h) => *source = Source::HeldSignal(h),
        None => return false,
    }
    true
}

/// 処理した映像を NDI / Spout へ渡す。送信が止まっていたら理由を画面に出す
fn send_outputs(
    shared: &Shared,
    width: u32,
    height: u32,
    aspect: (u32, u32),
    rate: (u32, u32),
    rgba: &[u8],
) {
    if let Some(e) = shared.outputs.push_video(width, height, aspect, rate, rgba) {
        shared.stats.lock().unwrap().error = Some(e);
    }
}

fn run(shared: Arc<Shared>, rx: Receiver<Cmd>) {
    let mut pipeline = Pipeline::new(shared.params.lock().unwrap().clone());
    pipeline.set_director(shared.director.clone());
    // 一時停止中に、OSD のページを最後に進めた時刻
    let mut paused_osd: Option<Instant> = None;
    let mut hd_adjust = InputAdjust::default();
    let mut crt_params = shared.params.lock().unwrap().crt.clone();
    let mut crt = Crt::new(true);
    let mut crt_seen = 0;
    let mut seen_version = 0;
    // 設定が同じでも、パラメータを反映し直す
    let mut reflect = false;
    // 帯の見た目の変更を入力に反映する時刻 (まだなら None)
    let mut fit_due: Option<Instant> = None;
    let mut seen_menu = 0;
    let mut tv = pipeline.standard();
    // MUSE の経路を通すか (入力の大きさ・周波数が変わるので、変わったら入力を開き直す)
    let mut muse_on = pipeline.params().hd();
    // DVD-Video の経路 (MUSE / W-VHS が有効ならそちらが優先)
    let mut dvd_on = pipeline.params().dvd.enabled;
    let mut dvd_gpu_on = false;
    // B フレーム枚数とフィールド動き補償が変わったら符号化状態 (並べ替え) を作り直す
    let mut dvd_coding = (
        pipeline.params().dvd.b_frames,
        pipeline.params().dvd.field_motion,
        pipeline.params().dvd.video,
    );
    let mut dvd_sim: Option<DvdSim> = None;
    let mut dvd_rgba = RgbaFrame::new(0, 0);
    let mut dvd_input = rarvs_ntsc::VideoFrame::new(0, 0);
    let mut dvd_field = 0u64;
    let mut dvd_ms = 0.0f32;
    let mut dvd_stats = rarvs_dvdvideo::DvdStats::default();
    // Video CD の経路 (DVD-Video / MUSE / W-VHS が有効ならそちらが優先)
    let mut vcd_on = pipeline.params().vcd.enabled;
    let mut vcd_coding = (
        pipeline.params().vcd.b_frames,
        pipeline.params().vcd.gop_frames,
        pipeline.params().vcd.motion_search,
    );
    let mut vcd_sim: Option<VcdSim> = None;
    let mut vcd_rgba = RgbaFrame::new(0, 0);
    let mut vcd_input = rarvs_ntsc::VideoFrame::new(0, 0);
    let mut vcd_field = 0u64;
    let mut vcd_ms = 0.0f32;
    let mut vcd_stats = rarvs_vcd::VcdStats::default();
    // 統計区間の積算 [ms] (camera, encode, tape, rf, decode, capture, crt)
    let mut stage_sum = [0.0f64; 7];
    // MUSE は 1 フレーム単位なので、復号フレーム数で割る (encode, tape, decode)
    let mut muse_sum = [0.0f64; 3];
    // LaserDisc の経路 (MUSE / W-VHS が有効ならそちらが優先。DVD/VCD より優先)
    let mut ld_on = pipeline.params().ld.enabled;
    let mut ld_sim: Option<LdSim> = None;
    let mut ld_timecode: Option<LdTimecode> = None;
    let mut ld_rgba = RgbaFrame::new(0, 0);
    let mut ld_input = rarvs_ntsc::VideoFrame::new(0, 0);
    let mut ld_field = 0u64;
    let mut ld_ms = 0.0f32;
    let mut ld_stats = rarvs_ld::LdStats::default();
    let mut ced_on = pipeline.params().ced.enabled;
    let mut ced_sim: Option<CedSim> = None;
    let mut ced_rgba = RgbaFrame::new(0, 0);
    let mut ced_input = rarvs_ntsc::VideoFrame::new(0, 0);
    let mut ced_field = 0u64;
    let mut ced_ms = 0.0f32;
    let mut ced_stats = CedStats::default();
    // コンポジットを通らない経路の OSD
    let mut route_osd = RouteOsd::with_director(shared.director.clone());
    let mut muse_worker: Option<MuseWorker> = None;
    // 最後に復号した MUSE のフレーム (RGBA)。復号が入力より遅いので、届くまでこれを出し続ける
    let mut muse_rgba: Vec<u8> = Vec::new();
    let mut aspect_rgba = RgbaFrame::new(0, 0);
    let mut muse_gpu = false;
    let mut muse_count = 0u32;
    // 方式が変わったときに開き直すため、今の入力の指定を覚えておく
    let mut spec = SourceSpec::Pattern;
    let mut source = Source::Still(rarvs_composite::pattern::color_bars(tv));
    shared.stats.lock().unwrap().source = source_name(&SourceSpec::Pattern);
    shared.stats.lock().unwrap().video_path = None;
    let mut recorder: Option<Recording> = None;
    let mut audio: Option<SourceAudio> = None;
    let mut next_deadline = Instant::now();
    let mut frame_id = 0u64;
    // 一時停止中に描き直す残りのフィールド数。
    // 1 フィールドだけ通すと片方の奇偶の行しか新しくならないので、止めているフレームは 2 フィールド通す
    let mut frozen_fields = 0u32;
    // 一時停止中でもパラメータの変更を反映するため、止めているフレームを描き直す
    let mut paused_dirty = false;
    let mut scope_seen = 0u32;
    // 最後に読んだ入力フレーム (一時停止したら、この絵を止めて出す)
    let mut last_input: Option<RgbFrame> = None;
    // 動画ファイルの、出し終えたフレーム (トラック番号付き)。巻き戻しの出だしに使う
    let mut history: VecDeque<(i64, RgbFrame)> = VecDeque::new();
    // HDR 動画の現在のフレーム (float のリニア光。`last_input` には一時停止用に 8 bit 版を残す)
    let mut live_linear: Option<rarvs_ntsc::LinearFrame>;
    // 一時停止中に MUSE へ流す残りフレーム数 (復号が 1 フレーム遅れるため)
    let mut muse_render = 0u32;
    // 映像が長さより先に終わった (音声だけが残っている)。最後のフレームを出したまま、再生時計が長さに着くまで待つ
    let mut holding_tail = false;
    let mut tracking = Tracking::default();
    let mut deck_sound = DeckSoundOutput::default();
    // 入っているカセットの番号と、装填待ち
    let mut tape = 0u32;
    let mut pending: Option<Pending> = None;
    // 装填待ちを切り上げた後に処理する命令
    let mut held: Option<Cmd> = None;
    // 停止中の画面
    let mut blank = RgbFrame::new(0, 0);
    let (mut window_start, mut window_count) = (Instant::now(), 0u32);

    loop {
        // ---- コマンド処理 ----
        loop {
            // 装填音を待つか。鳴らない音は待たない
            let waits = {
                let s = *shared.deck_sound.lock().unwrap();
                s.enabled
                    && s.wait
                    && s.volume * shared.monitor_volume() > 0.0
                    && deck_sound.usable()
                    && deck::available(&shared.params.lock().unwrap())
            };
            // 待ち終わったら、停止から動かす命令と同じ処理で始める
            let mut waited: Option<Pending> = None;
            let cmd = if let Some(p) = pending.take_if(|p| !waits || Instant::now() >= p.until) {
                waited = Some(p);
                // テープの経路から外れていたら、サーチはできないので再生する
                let search = matches!(p.mode, TapeMode::Cue | TapeMode::Review);
                let lost = search && !deck::available(&shared.params.lock().unwrap());
                Cmd::TapeMode(if lost { TapeMode::Play } else { p.mode }, channel().0)
            } else if let Some(c) = held.take() {
                c
            } else {
                match rx.try_recv() {
                    Ok(c) => c,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            };
            let cmd = match cmd {
                // 停止からの再生・一時停止は、テープの動作として扱う
                Cmd::SetPaused(paused, reply) if matches!(source, Source::Stopped) => {
                    Cmd::TapeMode(if paused { TapeMode::Stop } else { TapeMode::Play }, reply)
                }
                // 音声は再生を始めてから開くので、先に待ちを切り上げる (音声のない録画にしない)
                Cmd::StartRecording(..) if pending.is_some() => {
                    held = Some(cmd);
                    pending.as_mut().unwrap().until = Instant::now();
                    continue;
                }
                c => c,
            };
            match cmd {
                Cmd::Open(new_spec, reply) => {
                    holding_tail = false;
                    let before = mechanism(&shared.playback.lock().unwrap(), tape, pending.take().is_some());
                    // 先に古いソースを閉じる (同じカメラを開き直す場合のため)
                    source = Source::Still(rarvs_composite::pattern::color_bars(tv));
                    spec = SourceSpec::Pattern;
                    frozen_fields = 0;
                    last_input = None;
                    // 録画中に音声の取り込みを差し替えられないので、音声付きの録画は止める
                    stop_audio(&mut audio, &mut recorder, &shared);
                    let duration = match &new_spec {
                        SourceSpec::Stream(StreamSpec::File { path, .. }) => probe_duration(path),
                        SourceSpec::Signal { spec, .. } => signal::duration(spec),
                        _ => None,
                    };
                    let is_file = new_spec.file().is_some();
                    let r = open_source(&new_spec, tv, muse_on).map(|s| {
                        tape = tape.wrapping_add(1);
                        if waits && is_file && duration.is_some() && new_spec.signal().is_none() {
                            // 開けることは確かめた。挿入音と装填音が終わるまで、停止の画面で待つ
                            drop(s);
                            source = Source::Stopped;
                            (muse_render, next_deadline) = (0, Instant::now());
                            let mut p = shared.playback.lock().unwrap();
                            p.open(duration, false);
                            p.trick = Some(TapeMode::Stop);
                            let seconds = seconds_to_settle(&before, &mechanism(&p, tape, true));
                            let until = Instant::now() + Duration::from_secs_f32(seconds);
                            pending = Some(Pending { until, mode: TapeMode::Play, disturbed: true });
                        } else {
                            source = s;
                            audio = open_audio(&new_spec, &shared);
                            shared.playback.lock().unwrap().open(duration, is_file);
                        }
                        let mut st = shared.stats.lock().unwrap();
                        st.source = source_name(&new_spec);
                        st.video_path = new_spec.file().map(|p| p.to_string_lossy().into_owned());
                        st.signal = None;
                        st.error = None;
                        spec = new_spec;
                    });
                    if r.is_err() {
                        shared.playback.lock().unwrap().open(None, false);
                        shared.stats.lock().unwrap().signal = None;
                    } else {
                        tracking.disturb(&pipeline.params().deck, pipeline.params().seed);
                    }
                    *shared.signal.lock().unwrap() = spec.signal().cloned();
                    // 信号のファイルでは使う設定が変わるので、入れ替えのたびに反映し直す
                    reflect = true;
                    let _ = reply.send(r);
                }
                Cmd::StartRecording(path, reply) => {
                    if let Some(r) = recorder.take() {
                        let _ = r.finish();
                    }
                    // CRT シェーダーが効いていればその出力 (正方画素) を録画する
                    // (MUSE では CRT シェーダーを掛けない)
                    let p = pipeline.params();
                    let fmt = output_format(video_format(tv, muse_on), source_aspect(p), p);
                    let square = (!muse_on && crt.active(&crt_params))
                        .then(|| Crt::output_size(crt_params.height, fmt.aspect));
                    // 一時停止中は音声が進まないので、音声付きでは録画しない (映像と長さが合わなくなる)
                    let live_audio = if shared.playback.lock().unwrap().paused() {
                        None
                    } else {
                        audio.as_ref()
                    };
                    let deck_audio = {
                        let s = *shared.deck_sound.lock().unwrap();
                        s.enabled && s.record && deck::available(p)
                    };
                    let r = Recording::start(path, fmt, square, live_audio, deck_audio, pipeline.params())
                        .map(|r| {
                            shared.stats.lock().unwrap().recording = Some(r.display_path());
                            recorder = Some(r);
                        });
                    let _ = reply.send(r);
                }
                Cmd::StopRecording(reply) => {
                    shared.stats.lock().unwrap().recording = None;
                    let r = recorder.take().map(|r| r.finish()).unwrap_or(Ok(()));
                    let _ = reply.send(r);
                }
                Cmd::SetPaused(paused, reply) => {
                    holding_tail = false;
                    let relock = !paused && shared.playback.lock().unwrap().relocks();
                    let r = (|| -> Result<(), String> {
                        let (duration, playing, at) = {
                            let p = shared.playback.lock().unwrap();
                            (p.duration, p.playing(), p.position())
                        };
                        // 動画ファイル以外は何もしない
                        let Some(duration) = duration else {
                            return Ok(());
                        };
                        if let (Source::Deck(d), false) = (&mut source, paused) {
                            // 特殊再生から: 走行が落ち着いてから普通の再生に引き継ぐ
                            d.set_mode(TapeMode::Play);
                            shared.playback.lock().unwrap().trick = Some(TapeMode::Play);
                            return Ok(());
                        }
                        if paused && matches!(source, Source::Stopped) {
                            return Ok(());
                        }
                        if paused {
                            if let Source::Deck(d) = &source {
                                last_input = Some(d.still_frame());
                            }
                            shared.playback.lock().unwrap().pause();
                            frozen_fields = 0;
                            paused_dirty = false;
                            muse_render = 0;
                            // 音声は一時停止する (出力デバイスは開いたまま。画面は最後に読んだフレームを出したまま止める)
                            pause_audio(&mut audio, &mut recorder, &shared);
                            // 最後に読んだフレームを止めて出す (すでに止めていればそのまま)
                            if hold_signal(&mut source, &spec, at) || matches!(source, Source::HeldSignal(_)) {
                            } else if let Some(f) = last_input.take() {
                                source = Source::Frozen(f);
                            } else if !matches!(source, Source::Frozen(_)) {
                                source = Source::Still(rarvs_composite::pattern::color_bars(tv));
                            }
                            Ok(())
                        } else if !playing {
                            // 終わりで止まっていたら頭から
                            let t = if at >= duration - 0.05 { 0.0 } else { at };
                            source = start_playback(&spec, t, tv, muse_on, &mut audio, &shared)?;
                            frozen_fields = 0;
                            muse_render = 0;
                            last_input = None;
                            Ok(())
                        } else {
                            Ok(())
                        }
                    })();
                    if relock && r.is_ok() {
                        tracking.disturb(&pipeline.params().deck, pipeline.params().seed);
                    }
                    let _ = reply.send(r);
                }
                Cmd::Seek(seconds, reply) => {
                    holding_tail = false;
                    let r = (|| -> Result<(), String> {
                        let (duration, playing) = {
                            let p = shared.playback.lock().unwrap();
                            (p.duration, p.playing())
                        };
                        let Some(duration) = duration else {
                            return Err("動画ファイルを開いていません".into());
                        };
                        let t = seconds.clamp(0.0, duration);
                        if matches!(source, Source::Stopped) {
                            // 停止したまま、再生を始める位置だけを変える
                            shared.playback.lock().unwrap().base = t;
                            return Ok(());
                        }
                        tracking.disturb(&pipeline.params().deck, pipeline.params().seed);
                        if let Source::Deck(d) = &mut source {
                            // 特殊再生のまま、テープの位置だけを変える
                            d.seek(t);
                            mute_audio(audio.as_ref());
                            shared.playback.lock().unwrap().base = t;
                            return Ok(());
                        }
                        let at_spec = with_start(&spec, t).ok_or("動画ファイルを開いていません")?;
                        frozen_fields = 0;
                        if playing {
                            source = open_source(&at_spec, tv, muse_on)?;
                            // 音声付きの録画は途中で継ぎ足せないので終える
                            if let Some(SourceAudio::File(a)) = audio.as_ref() {
                                if a.alive() {
                                    // 出力デバイスは開いたまま、ffmpeg だけシーク先から読み直す
                                    finish_mux_recording(&mut recorder, &shared);
                                    a.seek(t);
                                } else {
                                    stop_audio(&mut audio, &mut recorder, &shared);
                                    audio = open_audio(&at_spec, &shared);
                                }
                            } else {
                                stop_audio(&mut audio, &mut recorder, &shared);
                                audio = open_audio(&at_spec, &shared);
                            }
                            last_input = None;
                            shared.playback.lock().unwrap().play_from(t);
                        } else {
                            // 一時停止中: シーク先の 1 フレームだけ出して止めておく
                            shared.playback.lock().unwrap().base = t;
                            if t < duration - 0.05 {
                                source = peek(&spec, t, tv, muse_on)?;
                                // 止めているフレームを描き直す (両方のフィールドを通す)
                                paused_dirty = true;
                            }
                            // 終端ではフレームが無いので、今の画面のまま止めておく
                        }
                        Ok(())
                    })();
                    let _ = reply.send(r);
                }
                Cmd::TapeMode(mode, reply) => {
                    let cut = pending.take();
                    if cut.is_some() && mode == TapeMode::Still {
                        // 待ちをやめて、停止のままにする
                        let _ = reply.send(Ok(()));
                        continue;
                    }
                    let idle = cut.is_none() && waited.is_none();
                    if idle && waits && mode != TapeMode::Stop && matches!(source, Source::Stopped) {
                        let disturbed = mode == TapeMode::Play;
                        if disturbed {
                            tracking.disturb(&pipeline.params().deck, pipeline.params().seed);
                        }
                        let p = shared.playback.lock().unwrap();
                        let seconds = seconds_to_settle(&mechanism(&p, tape, false), &mechanism(&p, tape, true));
                        pending = Some(Pending { until: Instant::now() + Duration::from_secs_f32(seconds), mode, disturbed });
                        let _ = reply.send(Ok(()));
                        continue;
                    }
                    let done = waited.or(cut).is_some_and(|p| p.disturbed);
                    let relock = mode == TapeMode::Play && !done && shared.playback.lock().unwrap().relocks();
                    let r = (|| -> Result<(), String> {
                        let (duration, playing, at) = {
                            let p = shared.playback.lock().unwrap();
                            (p.duration, p.playing(), p.position())
                        };
                        let duration = duration.ok_or("動画ファイルを開いていません")?;
                        if mode == TapeMode::Stop {
                            // 位置はそのままで映像を消す。音声は特殊再生と同じく、無音のまま流す (録画を続けられるように)
                            holding_tail = false;
                            mute_audio(audio.as_ref());
                            source = Source::Stopped;
                            (frozen_fields, muse_render, last_input) = (0, 0, None);
                            next_deadline = Instant::now();
                            let mut p = shared.playback.lock().unwrap();
                            (p.base, p.since, p.trick) = (at, None, Some(mode));
                            return Ok(());
                        }
                        // 普通に再生中・終わりで止まっている状態から「再生」
                        let plain = !matches!(source, Source::Deck(_));
                        if mode == TapeMode::Play && playing && plain {
                            return Ok(());
                        }
                        if mode == TapeMode::Play && (plain || at >= duration - 0.05) {
                            holding_tail = false;
                            let t = if at >= duration - 0.05 { 0.0 } else { at };
                            source = start_playback(&spec, t, tv, muse_on, &mut audio, &shared)?;
                            (frozen_fields, muse_render, last_input) = (0, 0, None);
                            return Ok(());
                        }
                        if plain {
                            let deck = match &spec {
                                SourceSpec::Stream(s) if deck::available(pipeline.params()) => {
                                    // 一時停止していたら、止めている絵から始める
                                    let shown = match &source {
                                        Source::Frozen(f) => Some(f.clone()),
                                        _ => last_input.take(),
                                    };
                                    DeckRun::new(s, video_format(tv, muse_on), duration, at, playing, shown)
                                }
                                _ => None,
                            };
                            match deck {
                                Some(d) => {
                                    // 通常再生で読んであったフレームを、読み込みが始まるまでの出だしに使う
                                    let mut near: Vec<_> =
                                        history.drain(..).map(|(k, f)| (k, StreamFrame::Rgb(f))).collect();
                                    if let Source::Stream(s) = &mut source && let Some(t0) = s.clock_start {
                                        let rate = 1.0 / video_format(tv, muse_on).period().as_secs_f64();
                                        let next = (t0 * rate).round() as i64 + s.frames as i64;
                                        near.extend((next..).zip(s.take_buffered()));
                                    }
                                    d.warm(near);
                                    source = Source::Deck(Box::new(d));
                                }
                                None if mode == TapeMode::Still => {
                                    // テープを通していないときは、普通の一時停止
                                    holding_tail = false;
                                    if matches!(source, Source::Stopped) {
                                        source = peek(&spec, at.min((duration - 0.2).max(0.0)), tv, muse_on)?;
                                        last_input = None;
                                        paused_dirty = true;
                                    }
                                    hold_signal(&mut source, &spec, at);
                                    shared.playback.lock().unwrap().pause();
                                    (frozen_fields, muse_render) = (0, 0);
                                    pause_audio(&mut audio, &mut recorder, &shared);
                                    if let Some(f) = last_input.take() {
                                        source = Source::Frozen(f);
                                        paused_dirty = true;
                                    }
                                    return Ok(());
                                }
                                None => {
                                    return Err("早送り・巻き戻しは、VHS テープ (アナログ記録) を通しているときに使えます".into());
                                }
                            }
                            holding_tail = false;
                            // 特殊再生のあいだ音声は切る (無音のまま流し、録画を続けられるようにする)
                            mute_audio(audio.as_ref());
                            next_deadline = Instant::now();
                        }
                        if let Source::Deck(d) = &mut source {
                            d.set_mode(mode);
                            if mode != TapeMode::Play {
                                mute_audio(audio.as_ref());
                            }
                            let mut p = shared.playback.lock().unwrap();
                            p.base = at;
                            p.since = None;
                            p.trick = Some(mode);
                        }
                        Ok(())
                    })();
                    if relock && r.is_ok() {
                        tracking.disturb(&pipeline.params().deck, pipeline.params().seed);
                    }
                    if let (Some(_), Err(e)) = (waited, &r) {
                        shared.stats.lock().unwrap().error = Some(e.clone());
                    }
                    let _ = reply.send(r);
                }
            }
        }

        // ---- メニュー表示 ----
        let v = shared.menu_version.load(Ordering::Acquire);
        if v != seen_menu {
            seen_menu = v;
            let menu = shared.menu.lock().unwrap().clone();
            route_osd.set_menu(menu.clone());
            pipeline.set_menu(menu);
            // 一時停止中でもメニュー表示を反映する
            paused_dirty = true;
        }

        // ---- パラメータ反映 ----
        let v = shared.params_version.load(Ordering::Acquire);
        let fit_settled = fit_due.is_some_and(|t| Instant::now() >= t);
        if v != seen_version || fit_settled || std::mem::take(&mut reflect) {
            seen_version = v;
            // 一時停止中でもパラメータの変更を反映する
            paused_dirty = true;
            let p = spec.effective(shared.params.lock().unwrap().clone());
            crt_params = p.crt.clone();
            let new_muse = p.hd();
            let new_dvd = p.dvd.enabled;
            let new_dvd_gpu = new_dvd && p.dvd.gpu && dvd_gpu().is_some();
            let new_dvd_coding = (p.dvd.b_frames, p.dvd.field_motion, p.dvd.video);
            let new_vcd = p.vcd.enabled;
            let new_vcd_coding = (p.vcd.b_frames, p.vcd.gop_frames, p.vcd.motion_search);
            let new_ld = p.ld.enabled;
            let new_ced = p.ced.enabled;
            // 映像入力の配置 (引き伸ばし / アスペクト比維持 / オリジナルサイズなど) が変わったら開き直す。
            // 帯の色・ぼかしはつまみを動かしている間に何度も変わるので、落ち着くのを待つ
            let new_fit = p.source.effective();
            let old_fit = spec_fit(&spec).filter(|fit| *fit != new_fit);
            let fit_changed = old_fit.is_some_and(|old| fit_settled || old.fit != new_fit.fit);
            fit_due = (old_fit.is_some() && !fit_changed).then(|| Instant::now() + BARS_SETTLE);
            if fit_changed {
                spec = with_fit(&spec, new_fit);
            }
            pipeline.set_params(p);
            if new_dvd != dvd_on || new_dvd_gpu != dvd_gpu_on || new_dvd_coding != dvd_coding {
                dvd_on = new_dvd;
                dvd_gpu_on = new_dvd_gpu;
                dvd_coding = new_dvd_coding;
                dvd_sim = None;
                dvd_field = 0;
            }
            if new_vcd != vcd_on || new_vcd_coding != vcd_coding {
                vcd_on = new_vcd;
                vcd_coding = new_vcd_coding;
                vcd_sim = None;
                vcd_field = 0;
            }
            if new_ld != ld_on {
                ld_on = new_ld;
                ld_sim = None;
                ld_field = 0;
            }
            if new_ced != ced_on {
                ced_on = new_ced;
                ced_sim = None;
                ced_field = 0;
            }
            if !new_muse {
                // MUSE の処理スレッドと最後のフレームを捨てる
                muse_worker = None;
                muse_rgba = Vec::new();
            }
            if !std::ptr::eq(pipeline.standard(), tv) || new_muse != muse_on {
                // テレビ方式 (または MUSE の有無) が変わった: 画像サイズ・フィールド周波数が変わるので
                // 入力を開き直す。録画中のファイルは途中でサイズを変えられないので止める
                tv = pipeline.standard();
                muse_on = new_muse;
                dvd_sim = None;
                dvd_field = 0;
                vcd_sim = None;
                vcd_field = 0;
                ld_sim = None;
                ld_field = 0;
                ced_sim = None;
                ced_field = 0;
                let mut st = shared.stats.lock().unwrap();
                st.muse = muse_on;
                if let Some(r) = recorder.take() {
                    let _ = r.finish();
                    st.recording = None;
                    st.error = Some("テレビ方式が変わったため録画を停止しました".into());
                }
                drop(st);
                // 画像は方式に合わせて毎フィールド配置し直すので開き直さなくてよい
                if !matches!(source, Source::Image(_) | Source::Deck(_) | Source::Stopped | Source::Signal(_) | Source::HeldSignal(_)) {
                    // 音声はそのまま流し続ける (方式が変わっても音声の処理だけを作り直す)
                    let (duration, playing, position) = {
                        let p = shared.playback.lock().unwrap();
                        (p.duration, p.playing(), p.position())
                    };
                    if duration.is_some() && !playing {
                        // 一時停止中: 新しい方式の大きさでその位置のフレームを読み直す
                        if duration.is_some_and(|d| position < d - 0.05) {
                            match peek_frame(&spec, position, tv, muse_on) {
                                Ok(f) => {
                                    source = Source::Frozen(f);
                                    frozen_fields = 2;
                                }
                                Err(e) => shared.stats.lock().unwrap().error = Some(e),
                            }
                        }
                    } else {
                        // 動画ファイルは今の位置から開き直す
                        source = Source::Still(rarvs_composite::pattern::color_bars(tv));
                        let reopen = match duration {
                            Some(_) => with_start(&spec, position).unwrap_or_else(|| spec.clone()),
                            None => spec.clone(),
                        };
                        match open_source(&reopen, tv, muse_on) {
                            Ok(s) => {
                                source = s;
                                last_input = None;
                            }
                            Err(e) => {
                                let mut st = shared.stats.lock().unwrap();
                                st.error = Some(e);
                                st.source = source_name(&SourceSpec::Pattern);
                                st.video_path = None;
                                spec = SourceSpec::Pattern;
                            }
                        }
                    }
                }
            } else if fit_changed && !matches!(source, Source::Image(_) | Source::Deck(_) | Source::Stopped | Source::Signal(_) | Source::HeldSignal(_)) {
                // 入力だけを開き直す。音声はそのまま流し続ける (位置は実時間で合わせている)
                let (duration, playing, position) = {
                    let p = shared.playback.lock().unwrap();
                    (p.duration, p.playing(), p.position())
                };
                if duration.is_some() && !playing {
                    // 一時停止中: その位置のフレームを新しい配置で読み直す
                    if duration.is_some_and(|d| position < d - 0.05) {
                        match peek_frame(&spec, position, tv, muse_on) {
                            Ok(f) => {
                                source = Source::Frozen(f);
                                frozen_fields = 2;
                            }
                            Err(e) => shared.stats.lock().unwrap().error = Some(e),
                        }
                    }
                } else {
                    let reopen = match duration {
                        Some(_) => with_start(&spec, position).unwrap_or_else(|| spec.clone()),
                        None => spec.clone(),
                    };
                    // カメラ・ウィンドウは同じデバイスを開き直すので先に離す。ファイルは並行に開ける
                    let is_file = matches!(spec, SourceSpec::Stream(StreamSpec::File { .. }));
                    if !is_file {
                        source = Source::Still(rarvs_composite::pattern::color_bars(tv));
                    }
                    match open_source(&reopen, tv, muse_on) {
                        Ok(s) => source = s,
                        Err(e) => {
                            let mut st = shared.stats.lock().unwrap();
                            st.error = Some(e);
                            if !is_file {
                                st.source = source_name(&SourceSpec::Pattern);
                                st.video_path = None;
                                spec = SourceSpec::Pattern;
                            }
                        }
                    }
                }
            }
        }

        // ---- 特殊再生 ----
        if let Source::Deck(d) = &mut source {
            if !deck::available(pipeline.params()) {
                // テープの経路から外れた: 普通の再生か一時停止に戻す
                let (t, still) = (d.position(), d.mode() == TapeMode::Still);
                let resumed = if still {
                    pause_audio(&mut audio, &mut recorder, &shared);
                    peek_frame(&spec, t, tv, muse_on).map(Source::Frozen)
                } else {
                    start_playback(&spec, t, tv, muse_on, &mut audio, &shared)
                };
                let frame = d.still_frame();
                source = resumed.unwrap_or_else(|e| {
                    shared.stats.lock().unwrap().error = Some(e);
                    Source::Frozen(frame)
                });
                if matches!(source, Source::Frozen(_)) {
                    let mut p = shared.playback.lock().unwrap();
                    (p.base, p.since, p.trick) = (t, None, None);
                }
                paused_dirty = true;
            } else {
                if let SourceSpec::Stream(s) = &spec {
                    d.retarget(s, video_format(tv, muse_on));
                }
                {
                    let mut p = shared.playback.lock().unwrap();
                    (p.base, p.trick) = (d.position(), Some(d.mode()));
                }
                if d.ended() {
                    let frame = d.still_frame();
                    stop_audio(&mut audio, &mut recorder, &shared);
                    source = Source::Frozen(frame);
                    let mut p = shared.playback.lock().unwrap();
                    (p.base, p.trick) = (p.duration.unwrap_or(0.0), None);
                    drop(p);
                    paused_dirty = true;
                } else {
                    match d.handoff() {
                        Handoff::None => {}
                        Handoff::PrepareAudio(t) => {
                            if let Some(SourceAudio::File(a)) = audio.as_ref() {
                                a.seek(t);
                            }
                        }
                        Handoff::Unmute => match audio.as_ref() {
                            Some(SourceAudio::File(a)) if a.alive() => a.set_muted(false),
                            // 音声が先に終わっていた。音声付きで録画中なら、録画を切らずに無音のまま続ける
                            _ if !recorder.as_ref().is_some_and(Recording::has_audio) => {
                                audio = with_start(&spec, d.position()).and_then(|s| open_audio(&s, &shared));
                            }
                            _ => {}
                        },
                        Handoff::Stream(t, s) => {
                            source = Source::Stream(*s);
                            last_input = None;
                            shared.playback.lock().unwrap().play_from(t);
                        }
                    }
                }
            }
        }
        if !matches!(source, Source::Stream(_)) {
            history.clear();
        }
        if !matches!(source, Source::Deck(_)) {
            pipeline.set_tape_scan(None);
            pipeline.set_still_hold(false);
        }

        // ---- デッキの動作音 ----
        let settings = *shared.deck_sound.lock().unwrap();
        // 録画に入れる音には、モニター音量を掛けない
        let recorded_deck = {
            let velocity = if let Source::Deck(d) = &source { Some(d.velocity()) } else { None };
            let audible = settings.enabled && deck::available(pipeline.params()) && shared.export_cancel.lock().unwrap().is_none();
            let gain = if audible { settings.volume } else { 0.0 };
            let state = mechanism(&shared.playback.lock().unwrap(), tape, pending.is_some());
            let state = deck_state(state, velocity, tv, pipeline.params().deck.tape_speed.alignment(), gain);
            DeckState { low_pass: settings.low_pass, ..state }
        };
        let state = settings.enabled.then(|| DeckState { gain: recorded_deck.gain * shared.monitor_volume(), ..recorded_deck });
        deck_sound.update(state, {
            let shared = shared.clone();
            move |e| shared.stats.lock().unwrap().error = Some(e)
        });

        // 書き出し中はプレビューを止めて、書き出し処理に CPU/GPU を譲る
        if shared.export_cancel.lock().unwrap().is_some() {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        // ---- 入力 ----
        // 動画ファイルを一時停止しているあいだは入力を読まない。
        // 止めているフレームは、パラメータ・メニュー・CRT シェーダーが変わったときと
        // シークしたときだけ描き直す
        let paused = shared.playback.lock().unwrap().paused();
        // トラッキング: 動画ファイルをアナログのテープに通しているときだけ
        let offset = {
            let p = pipeline.params();
            let mut play = shared.playback.lock().unwrap();
            let on = play.duration.is_some() && deck::available(p);
            tracking.step(&p.deck, p.seed, tv.field_rate, on && play.mode() == TapeMode::Play);
            let offset = if on { tracking.offset() } else { 0.0 };
            play.tracking = (offset, on && tracking.searching());
            offset
        };
        // サーチ・スチルでは、ずれをヘッドの軌跡の計算に入れる
        let searching = matches!(&source, Source::Deck(d) if d.mode() != TapeMode::Play);
        let profile = if searching { Vec::new() } else { tracking::rf_profile(&pipeline.params().deck, offset, tv.raster_lines) };
        pipeline.set_tracking(profile);
        if paused {
            // 絵は止まっていても、OSD のページは実時間で進める。見た目が変わるときだけ描き直す
            // (描き直しは両フィールドを通すので、フレームの周期より速くは進めない)
            let p = &pipeline.params().osd;
            let dt = paused_osd.map_or(0.0, |t| t.elapsed().as_secs_f64());
            if p.enabled && (paused_osd.is_none() || dt >= 2.0 / tv.field_rate as f64) {
                paused_osd = Some(Instant::now());
                let play = shared.playback.lock().unwrap();
                let signals = osd_signals(&play, pending.is_some(), recorder.is_some(), Some(play.position()), None);
                drop(play);
                paused_dirty |= shared.director.lock().unwrap().drive(p, signals, dt);
            }
            // 止めている間にオシロスコープを開いたり信号を選び直したりしたら、その信号を取るために描き直す
            let scope_now = shared.scope_active.load(Ordering::Relaxed);
            let scope_opened = scope_now & !std::mem::replace(&mut scope_seen, scope_now) != 0;
            let dirty = std::mem::take(&mut paused_dirty) || (scope_opened && !muse_on);
            // MUSE では CRT シェーダーを掛けない (読み直しの印を消費しない) ので条件に入れない
            let crt = !muse_on && shared.crt_reload.load(Ordering::Acquire);
            // 止めているフレームを描き直すときは、両方のフィールド (偶奇) を通して画面全体を新しくする
            if (dirty || crt) && !muse_on {
                frozen_fields = frozen_fields.max(2);
            }
            // MUSE は復号が 1 フレーム遅れるので、出力が届くまで数フレーム通す
            if dirty && muse_on {
                muse_render = 3;
            }
            if frozen_fields == 0 && muse_render == 0 {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        }
        if !paused {
            paused_osd = None;
        }
        if holding_tail {
            let (duration, position) = {
                let p = shared.playback.lock().unwrap();
                (p.duration, p.position())
            };
            if duration.is_none_or(|d| position >= d - 0.02) {
                holding_tail = false;
                stop_audio(&mut audio, &mut recorder, &shared);
                let mut p = shared.playback.lock().unwrap();
                p.base = p.duration.unwrap_or(position);
                p.since = None;
                drop(p);
                frozen_fields = 0;
                continue;
            }
        }
        let mut pace = || {
            // 静止画はフィールド周波数 (NTSC なら 59.94 Hz、MUSE なら 30 Hz のフレーム) で流す
            let now = Instant::now();
            if next_deadline > now {
                std::thread::sleep(next_deadline - now);
            }
            let period = video_format(tv, muse_on).period();
            next_deadline = (next_deadline + period).max(Instant::now() - period);
            period
        };
        // タイムコードは動画の位置に合わせる (動画以外は処理の通し番号)
        let mut seconds = {
            let p = shared.playback.lock().unwrap();
            p.duration.map(|_| p.position())
        };
        pipeline.set_timecode(seconds.map(|t| (t * tv.field_rate as f64 / 2.0) as u64));
        let audio_levels = shared.audio_levels.take();
        pipeline.set_audio_levels(audio_levels);
        let image_params = pipeline.params().image.clone();
        let bars = pipeline.params().source.bars;
        let input = match &mut source {
            Source::Still(f) => {
                pace();
                EngineInput::Rgb(f)
            }
            Source::YiqPattern(f) => {
                pace();
                EngineInput::Yiq(f)
            }
            Source::Image(s) => {
                let period = pace();
                match s.render_on(&image_params, &bars, &raster(tv, muse_on), period.as_secs_f32()) {
                    StillFrame::Rgb(f) => EngineInput::Rgb(f),
                    StillFrame::Linear(f) => EngineInput::Linear(f),
                }
            }
            Source::Stream(s) => match s.recv_timeout(Duration::from_millis(100)) {
                Ok(sf) => {
                    let (f, lin) = match sf {
                        crate::ffmpeg::StreamFrame::Rgb(f) => (f, None),
                        crate::ffmpeg::StreamFrame::Linear(l) => (l.to_rgb(), Some(l)),
                    };
                    // 動画ファイルは再生時計に合わせて出す: 早く届いたら待ち、遅れていたら捨てて追いつく
                    if let Some(t0) = s.clock_start {
                        let n = s.frames;
                        s.frames += 1;
                        let period = video_format(tv, muse_on).period().as_secs_f64();
                        let pts = t0 + n as f64 * period;
                        pipeline.set_timecode(Some(((pts / period).round() / 2.0) as u64));
                        seconds = Some(pts);
                        if n == 0 {
                            shared.playback.lock().unwrap().reanchor(t0);
                            history.clear();
                        } else if let (Some(prev), true) = (last_input.take(), deck::available(pipeline.params())) {
                            if history.len() >= HISTORY_FRAMES {
                                history.pop_front();
                            }
                            history.push_back(((t0 / period).round() as i64 + n as i64 - 1, prev));
                        }
                        let pos = shared.playback.lock().unwrap().position();
                        if pos < pts {
                            std::thread::sleep(Duration::from_secs_f64((pts - pos).min(0.1)));
                        } else if pos - pts > period * 4.0 {
                            last_input = Some(f);
                            continue;
                        }
                    }
                    // 一時停止したときに絵を止められるよう、最後のフレームは手元に残す
                    last_input = Some(f);
                    live_linear = lin;
                    match live_linear.as_ref() {
                        Some(l) => EngineInput::Linear(l),
                        None => EngineInput::Rgb(last_input.as_ref().unwrap()),
                    }
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    // 最後まで読めた動画ファイルは一時停止する (画面は最後のフレームのまま)
                    let ended = s.ended();
                    let tail = s.stderr_tail();
                    let (duration, position) = {
                        let p = shared.playback.lock().unwrap();
                        (p.duration, p.position())
                    };
                    if matches!(spec, SourceSpec::Stream(StreamSpec::File { .. }))
                        && (ended || duration.is_some_and(|d| position + 0.5 >= d))
                    {
                        // 映像が長さより先に終わった (音声のほうが長い): 最後のフレームのまま長さまで待つ
                        if ended && duration.is_some_and(|d| position + 0.3 < d) {
                            holding_tail = true;
                            source = match last_input.take() {
                                Some(f) => Source::Frozen(f),
                                None => Source::Still(rarvs_composite::pattern::color_bars(tv)),
                            };
                            frozen_fields = 0;
                            continue;
                        }
                        stop_audio(&mut audio, &mut recorder, &shared);
                        // 長さが分からないファイルは、最後まで読めた位置を長さにする
                        let end = duration.unwrap_or(position.max(0.05));
                        {
                            let mut p = shared.playback.lock().unwrap();
                            p.duration = Some(end);
                            p.base = end;
                            p.since = None;
                        }
                        // 最後に読んだフレームを止めて出しておく (パラメータの変更も反映する)
                        source = match last_input.take() {
                            Some(f) => Source::Frozen(f),
                            None => Source::Still(rarvs_composite::pattern::color_bars(tv)),
                        };
                        frozen_fields = 0;
                        continue;
                    }
                    let mut st = shared.stats.lock().unwrap();
                    st.error = Some(if tail.is_empty() {
                        "入力が終了しました (詳細なログはありません)".into()
                    } else {
                        format!("入力が終了しました: {tail}")
                    });
                    st.source = source_name(&SourceSpec::Pattern);
                    st.video_path = None;
                    drop(st);
                    stop_audio(&mut audio, &mut recorder, &shared);
                    source = Source::Still(rarvs_composite::pattern::color_bars(tv));
                    spec = SourceSpec::Pattern;
                    shared.playback.lock().unwrap().open(None, false);
                    continue;
                }
            },
            Source::Signal(s) => match s.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(d)) => {
                    let pts = d.time;
                    let pos = {
                        let mut p = shared.playback.lock().unwrap();
                        // 復号が実時間に間に合わないときは、コマを捨てずに遅らせて出す
                        if !s.shown() || p.position() - pts > 0.1 {
                            p.reanchor(pts);
                        }
                        p.position()
                    };
                    if pos < pts {
                        std::thread::sleep(Duration::from_secs_f64((pts - pos).min(0.1)));
                    }
                    pipeline.set_timecode(Some((pts * tv.field_rate as f64 / 2.0) as u64));
                    seconds = Some(pts);
                    if (pipeline.field_index() & 1) as u8 != d.field.parity {
                        pipeline.skip_field();
                    }
                    shared.stats.lock().unwrap().signal = Some(d.quality);
                    EngineInput::Signal(&s.show(d).field)
                }
                Err(RecvTimeoutError::Timeout) => continue,
                end => {
                    // 終わりまで読んだか、読めなくなった: 最後の絵のまま止める
                    let shown = s.shown();
                    let mut p = shared.playback.lock().unwrap();
                    if let Ok(Err(e)) = end {
                        shared.stats.lock().unwrap().error = Some(e);
                    } else {
                        p.base = p.duration.unwrap_or(0.0);
                        if !shown {
                            shared.stats.lock().unwrap().error = Some("この位置には、復号できる長さの信号がありません".into());
                        }
                    }
                    p.since = None;
                    drop(p);
                    source = Source::HeldSignal(s.hold());
                    paused_dirty = true;
                    continue;
                }
            },
            Source::HeldSignal(h) => match h.field((pipeline.field_index() & 1) as u8) {
                Some(d) => EngineInput::Signal(&d.field),
                None => {
                    source = Source::Still(RgbFrame::new(tv.image_size().0, tv.image_size().1));
                    continue;
                }
            },
            Source::Deck(d) => {
                pace();
                let parity = (pipeline.field_index() & 1) as u8;
                let (_, scan, number) = d.field(pipeline.params(), tv, parity, offset);
                pipeline.set_still_hold(d.holds_still());
                pipeline.set_tape_scan(Some(scan));
                pipeline.set_timecode(Some(number));
                EngineInput::Rgb(d.frame())
            }
            Source::Stopped => {
                pace();
                let (w, h) = tv.image_size();
                if (blank.width, blank.height) != (w, h) {
                    blank = RgbFrame::new(w, h);
                }
                let color = standby_color(pipeline.params());
                blank.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&color));
                EngineInput::Rgb(&blank)
            }
            Source::Frozen(f) => {
                if holding_tail {
                    pace();
                }
                EngineInput::Rgb(f)
            }
        };

        // ---- OSD のページ ----
        if !paused && pipeline.params().osd.enabled {
            let play = shared.playback.lock().unwrap();
            let signals = osd_signals(&play, pending.is_some(), recorder.is_some(), seconds, audio_levels);
            drop(play);
            let dt = video_format(tv, muse_on).period().as_secs_f64();
            shared.director.lock().unwrap().drive(&pipeline.params().osd, signals, dt);
        }

        // ---- MUSE ----
        // VHS / NTSC の経路の代わりに MUSE のエンコード → 伝送路 → デコードを通す。
        // 別スレッドで回し、処理中に来た入力は捨てる (GPU なら間に合い、CPU ではコマ落ちする)
        if muse_on {
            let output = hd_screen(crate::muse::FORMAT.size);
            let screen = match &input {
                EngineInput::Rgb(f) => hd_screen((f.width, f.height)),
                EngineInput::Linear(f) => hd_screen((f.width, f.height)),
                EngineInput::Yiq(_) | EngineInput::Signal(_) => output,
            };
            route_osd.begin(pipeline.params(), screen, output, seconds, audio_levels);
            let worker = muse_worker.get_or_insert_with(MuseWorker::start);
            // 処理スレッドが空いているときだけ入力を渡す (処理格子への変換は処理スレッド側で行う)。
            // 一時停止中は描き直しの残り回数があるときだけ流す
            if worker.idle() && (!paused || muse_render > 0) {
                let owned = match input {
                    EngineInput::Rgb(f) => Some(adjust_hd_input(
                        &mut hd_adjust,
                        MuseIn::Rgb(f),
                        &pipeline.params().input,
                    )),
                    EngineInput::Linear(f) => Some(adjust_hd_input(
                        &mut hd_adjust,
                        MuseIn::Linear(f),
                        &pipeline.params().input,
                    )),
                    EngineInput::Yiq(_) | EngineInput::Signal(_) => None,
                };
                if let Some(mut owned) = owned {
                    route_osd.burn_hd_input(&mut owned);
                    let p = pipeline.params();
                    if worker.submit(owned, &p.muse, &p.wvhs, p.seed) && paused {
                        // 一時停止中の描き直しは、出力が届くまで数フレームだけ流す
                        muse_render = muse_render.saturating_sub(1);
                    }
                }
            }
            let fresh = worker.latest.lock().unwrap().take();
            if let Some(mut o) = fresh {
                route_osd.burn_output(&mut o.rgba);
                // 一時停止中の描き直しは、出力が届いたところで止める
                if paused {
                    muse_render = 0;
                }
                let p = pipeline.params();
                let (rw, rh) = crate::muse::FORMAT.size;
                let conv = aspect::convert_raw(
                    &o.rgba,
                    rw,
                    rh,
                    aspect::SIXTEEN_NINE,
                    p.output.screen(),
                    &mut aspect_rgba,
                );
                let (w, h) = if conv.converted {
                    let dims = (aspect_rgba.width, aspect_rgba.height);
                    muse_rgba = std::mem::take(&mut aspect_rgba.data);
                    aspect_rgba = RgbaFrame::new(0, 0);
                    dims
                } else {
                    muse_rgba = o.rgba;
                    (rw, rh)
                };
                muse_sum[0] += o.timings.encode_ms as f64;
                muse_sum[1] += o.timings.tape_ms as f64;
                muse_sum[2] += o.timings.decode_ms as f64;
                muse_gpu = o.gpu;
                muse_count += 1;
                frame_id += 1;
                let mut slot = shared.frame.lock().unwrap();
                slot.id = frame_id;
                slot.bytes.clear();
                slot.bytes.extend_from_slice(&frame_id.to_le_bytes());
                slot.bytes.extend_from_slice(&(w as u32).to_le_bytes());
                slot.bytes.extend_from_slice(&(h as u32).to_le_bytes());
                slot.bytes.extend_from_slice(&conv.aspect.0.to_le_bytes());
                slot.bytes.extend_from_slice(&conv.aspect.1.to_le_bytes());
                slot.bytes.extend_from_slice(&muse_rgba);
                drop(slot);
                let rate = video_format(tv, muse_on).rate;
                send_outputs(&shared, w as u32, h as u32, conv.aspect, rate, &muse_rgba);
            }
            // 録画は入力の周波数で、最後に復号したフレームを繰り返して書く
            if let Some(r) = &mut recorder
                && !muse_rgba.is_empty()
                && !r.push(&muse_rgba, recorded_deck)
            {
                if let Some(r) = recorder.take() {
                    let _ = r.finish();
                }
                let mut st = shared.stats.lock().unwrap();
                st.recording = None;
                st.error = Some("録画が中断されました".into());
            }
            window_count += 1;
            let el = window_start.elapsed();
            if el >= shared.stats_interval() {
                let mut st = shared.stats.lock().unwrap();
                st.muse = true;
                st.fields_per_sec = window_count as f32 / el.as_secs_f32();
                st.muse_fps = muse_count as f32 / el.as_secs_f32();
                st.muse_gpu = muse_gpu;
                st.camera_ms = 0.0;
                if muse_count > 0 {
                    let m = muse_count as f64;
                    st.encode_ms = (muse_sum[0] / m) as f32;
                    st.tape_ms = (muse_sum[1] / m) as f32;
                    st.decode_ms = (muse_sum[2] / m) as f32;
                }
                st.rf_ms = 0.0;
                st.capture_ms = 0.0;
                st.crt_ms = 0.0;
                st.codec_q = None;
                st.codec_kbit = None;
                muse_sum = [0.0; 3];
                stage_sum = [0.0; 7];
                window_start = Instant::now();
                window_count = 0;
                muse_count = 0;
            }
            continue;
        }

        // ---- 処理 ----
        // DVD-Video は MPEG-2 の符号化 → ディスク → 復号 → プレイヤー接続を経た映像を出す。
        // MUSE / W-VHS が有効なときはそちらを優先する。
        // 停止中の画面はプレイヤーが作るので、ディスクを通さない。
        let standby = shared.playback.lock().unwrap().mode() == TapeMode::Stop;
        let dvd_shape = dvd_on && !ld_on && !ced_on;
        let ld = ld_on && !standby;
        let ced = ced_on && !ld_on && !standby;
        let dvd = dvd_shape && !standby;
        let vcd = vcd_on && !ld && !ced && !dvd && !standby;
        // 経路の縦横比と最終画面の設定は、`process_field` の可変借用より前に控える
        let output_params = pipeline.params().output.clone();
        let dvd_aspect = pipeline.params().dvd.aspect;
        if ld || ced || dvd || vcd {
            let p = pipeline.params();
            let screen = sd_screen(tv, source_aspect(p));
            route_osd.begin(p, screen, screen, seconds, audio_levels);
        }
        let out: &RgbaFrame = if ld {
            let p = pipeline.params();
            let rgb = input.rgb();
            let (w, h) = tv.image_size();
            if ld_sim.is_none() {
                ld_timecode = None;
            }
            let display = ld_timecode.get_or_insert_with(|| LdTimecode::new(tv));
            let sim = ld_sim.get_or_insert_with(|| {
                LdSim::new(LdFormat {
                    active_width: w,
                    frame_lines: h,
                    field_rate_num: if tv.is_pal() { 50 } else { 60_000 },
                    field_rate_den: if tv.is_pal() { 1 } else { 1001 },
                    pal: tv.is_pal(),
                })
            });
            sim.set_decoder_params(&p.decoder);
            sim.set_cable_params(&p.cable);
            let parity = (ld_field & 1) as u8;
            let frame_no = ld_field / 2;
            ld_field += 1;
            rgb_to_video(&rgb, &mut ld_input);
            route_osd.burn_input(&mut ld_input);
            let t = Instant::now();
            let frame = sim.process_with(&ld_input, parity, frame_no, &p.ld, p.seed, |f| display.overlay(f, p));
            ld_ms = t.elapsed().as_secs_f32() * 1e3;
            video_to_rgba(frame, &mut ld_rgba);
            route_osd.burn_output(&mut ld_rgba.data);
            ld_stats = sim.stats();
            &ld_rgba
        } else if ced {
            let p = pipeline.params();
            let rgb = input.rgb();
            let sim = ced_sim.get_or_insert_with(|| CedSim::new(ced_format(tv)));
            sim.set_decoder_params(&p.decoder);
            sim.set_cable_params(&p.cable);
            rgb_to_video(&rgb, &mut ced_input);
            route_osd.burn_input(&mut ced_input);
            let t = Instant::now();
            let frame = sim.process(&ced_input, (ced_field & 1) as u8, ced_field / 2, &p.ced, p.seed);
            ced_field += 1;
            ced_ms = t.elapsed().as_secs_f32() * 1e3;
            video_to_rgba(frame, &mut ced_rgba);
            route_osd.burn_output(&mut ced_rgba.data);
            ced_stats = sim.stats();
            &ced_rgba
        } else if dvd {
            let p = pipeline.params();
            let rgb = input.rgb();
            let (w, h) = tv.image_size();
            let sim = dvd_sim.get_or_insert_with(|| {
                let fmt = DvdFormat {
                    active_width: w,
                    frame_lines: h,
                    field_rate: tv.field_rate,
                    pal: tv.is_pal(),
                };
                let mut sim = DvdSim::new(fmt);
                if dvd_gpu_on && let Some(gpu) = dvd_gpu() {
                    sim = sim.with_gpu(gpu);
                }
                sim
            });
            // 受像機の NTSC/PAL デコーダ設定 (Y/C 分離など) をそのまま使う
            sim.set_decoder_params(&p.decoder);
            sim.set_cable_params(&p.cable);
            let parity = (dvd_field & 1) as u8;
            let frame_no = dvd_field / 2;
            dvd_field += 1;
            rgb_to_video(&rgb, &mut dvd_input);
            route_osd.burn_input(&mut dvd_input);
            let t = Instant::now();
            let frame = sim.process(&dvd_input, parity, frame_no, &p.dvd, p.seed, p.dvd.output);
            dvd_ms = t.elapsed().as_secs_f32() * 1e3;
            video_to_rgba(frame, &mut dvd_rgba);
            route_osd.burn_output(&mut dvd_rgba.data);
            dvd_stats = sim.stats();
            &dvd_rgba
        } else if vcd {
            let p = pipeline.params();
            let rgb = input.rgb();
            let (w, h) = tv.image_size();
            let sim = vcd_sim.get_or_insert_with(|| {
                VcdSim::new(VcdFormat {
                    active_width: w,
                    frame_lines: h,
                    field_rate_num: if tv.is_pal() { 50 } else { 60_000 },
                    field_rate_den: if tv.is_pal() { 1 } else { 1001 },
                    pal: tv.is_pal(),
                })
            });
            let parity = (vcd_field & 1) as u8;
            let frame_no = vcd_field / 2;
            vcd_field += 1;
            rgb_to_video(&rgb, &mut vcd_input);
            route_osd.burn_input(&mut vcd_input);
            let t = Instant::now();
            let frame = sim.process(&vcd_input, parity, frame_no, &p.vcd, p.seed);
            vcd_ms = t.elapsed().as_secs_f32() * 1e3;
            video_to_rgba(frame, &mut vcd_rgba);
            route_osd.burn_output(&mut vcd_rgba.data);
            vcd_stats = sim.stats();
            &vcd_rgba
        } else if standby {
            let color = standby_color(pipeline.params());
            pipeline.process_standby(color)
        } else {
            match input {
                EngineInput::Rgb(f) => pipeline.process_field(f),
                EngineInput::Linear(f) => pipeline.process_field_linear(f),
                EngineInput::Yiq(f) => pipeline.process_field_yiq(f),
                EngineInput::Signal(f) => pipeline.process_signal(f),
            }
        };

        // ---- 最終画面の縦横比 ----
        // すべての経路 (VHS / NTSC・MUSE・W-VHS・LD・DVD・VCD) の出力を、
        // 4:3 / 16:9 へ引き伸ばすか、縦横比を保ってレターボックスにする。
        let src_aspect = if dvd_shape {
            dvd_aspect.ratio()
        } else {
            aspect::FOUR_THREE
        };
        let conv = aspect::convert(
            out,
            src_aspect,
            output_params.screen(),
            &mut aspect_rgba,
        );
        let out = conv.frame(out, &aspect_rgba);
        let screen_aspect = conv.aspect;

        // ---- ブラウン管 ----
        if shared.crt_reload.swap(false, Ordering::AcqRel) {
            crt.reload();
        }
        // 録画中は録画の大きさ、そうでなければプレビュー画面の大きさで描く
        let vh = shared.viewport_height.load(Ordering::Relaxed);
        let height = match &recorder {
            Some(r) => r.rec.size.1,
            // 送信中も、プレビューの大きさで送り先の画像の大きさが変わらないようにする
            None if vh > 0 && !shared.outputs.active() => vh,
            None => crt_params.height,
        };
        let t = Instant::now();
        let shown = crt.process(&crt_params, out, height, screen_aspect);
        let crt_time = t.elapsed();
        let (dw, dh, dpx) = shown.unwrap_or((out.width as u32, out.height as u32, &out.data));

        frame_id += 1;
        {
            let mut slot = shared.frame.lock().unwrap();
            slot.id = frame_id;
            slot.bytes.clear();
            slot.bytes.extend_from_slice(&frame_id.to_le_bytes());
            slot.bytes.extend_from_slice(&dw.to_le_bytes());
            slot.bytes.extend_from_slice(&dh.to_le_bytes());
            slot.bytes.extend_from_slice(&screen_aspect.0.to_le_bytes());
            slot.bytes.extend_from_slice(&screen_aspect.1.to_le_bytes());
            slot.bytes.extend_from_slice(dpx);
            if shown.is_some() {
                slot.bytes
                    .extend_from_slice(&(out.width as u32).to_le_bytes());
                slot.bytes
                    .extend_from_slice(&(out.height as u32).to_le_bytes());
                slot.bytes.extend_from_slice(&out.data);
            }
        }
        let rate = video_format(tv, muse_on).rate;
        send_outputs(&shared, dw, dh, screen_aspect, rate, dpx);
        if let Some(r) = &mut recorder {
            let err = if r.rec.size != (dw, dh) {
                Some("CRT シェーダーの切り替えで画像の大きさが変わったため録画を停止しました")
            } else if !r.push(dpx, recorded_deck) {
                Some("録画が中断されました")
            } else {
                None
            };
            if let Some(e) = err {
                if let Some(r) = recorder.take() {
                    let _ = r.finish();
                }
                let mut st = shared.stats.lock().unwrap();
                st.recording = None;
                st.error = Some(e.into());
            }
        }

        // オシロスコープ・生信号ビュー: 開いているときだけ最新フィールドの信号を写す
        let scope_flags = shared.scope_active.load(Ordering::Relaxed);
        if scope_flags != 0 && !dvd && !vcd {
            let want = scope_flags & scope::WANT_RECEIVER != 0;
            let (field, receiver) = if ld {
                let sim = ld_sim.as_ref().unwrap();
                (sim.composite(), want.then(|| sim.receiver_signals()))
            } else if ced {
                let sim = ced_sim.as_ref().unwrap();
                (sim.composite(), want.then(|| sim.receiver_signals()))
            } else {
                (pipeline.composite(), want.then(|| pipeline.receiver_signals()))
            };
            let f = ScopeField::from_field(frame_id, field).with_receiver(receiver.flatten());
            shared.scope.lock().unwrap().push(f);
        }

        if crt.info_version != crt_seen {
            crt_seen = crt.info_version;
            *shared.crt_info.lock().unwrap() = crt.info().clone();
            shared.stats.lock().unwrap().crt_version = crt_seen;
        }

        // ---- 統計 ----
        // このフィールドの各段の処理時間を積算する。区間の終わりにフィールド数で割り、
        // 1 フィールドあたりの平均として報告する (瞬時値だと符号化フィールドだけが跳ねる)。
        {
            let t = pipeline.timings;
            if ld {
                stage_sum[1] += ld_ms as f64;
            } else if ced {
                stage_sum[1] += ced_ms as f64;
            } else if dvd {
                stage_sum[1] += dvd_ms as f64;
            } else if vcd {
                stage_sum[1] += vcd_ms as f64;
            } else {
                // 入力の画質調整もカメラと同じ前段として数える
                stage_sum[0] += (t.input + t.camera).as_secs_f64() * 1e3;
                stage_sum[1] += t.encode.as_secs_f64() * 1e3;
                stage_sum[2] += t.tape.as_secs_f64() * 1e3;
                stage_sum[3] += t.rf.as_secs_f64() * 1e3;
                stage_sum[4] += t.decode.as_secs_f64() * 1e3;
                stage_sum[5] += t.capture.as_secs_f64() * 1e3;
            }
            stage_sum[6] += crt_time.as_secs_f64() * 1e3;
        }
        window_count += 1;
        let el = window_start.elapsed();
        if el >= shared.stats_interval() {
            let mut st = shared.stats.lock().unwrap();
            st.muse = false;
            st.dvd = dvd;
            st.dvd_gpu = dvd && dvd_sim.as_ref().is_some_and(|s| s.on_gpu());
            st.vcd = vcd;
            st.ld = ld;
            if ld {
                let p = pipeline.params();
                st.ld_label = if matches!(p.ld.disc.disc_type, rarvs_ld::LdDiscType::Cav) {
                    format!("CAV #{}", ld_stats.cav_picture)
                } else {
                    format!(
                        "CLV {}:{:02}:{:02}",
                        ld_stats.clv_hours, ld_stats.clv_minutes, ld_stats.clv_seconds
                    )
                };
                st.ld_dropouts = ld_stats.dropouts;
            }
            st.ced = ced;
            if ced {
                st.ced_label = format!("{:02}", (ced_stats.seconds / 60.0) as u32);
                st.ced_substituted = ced_stats.substituted_percent;
                st.ced_skips = ced_stats.skips;
                st.ced_kicks = ced_stats.kicks;
            }
            st.fields_per_sec = window_count as f32 / el.as_secs_f32();
            // 区間の積算を 1 フィールドあたりの平均へ。MPEG の経路は符号化する
            // フィールドと表示だけのフィールドで時間が大きく違うため、瞬時値は使わない。
            let n = window_count.max(1) as f64;
            let avg = stage_sum.map(|v| (v / n) as f32);
            st.camera_ms = avg[0];
            st.encode_ms = avg[1];
            st.tape_ms = avg[2];
            st.rf_ms = avg[3];
            st.decode_ms = avg[4];
            st.capture_ms = avg[5];
            st.crt_ms = avg[6];
            if ld || ced {
                st.codec_q = None;
                st.codec_kbit = None;
            } else if dvd {
                // MPEG-2 符号化・ディスク・復号・プレイヤー接続を encode にまとめて数える
                st.codec_q = Some(dvd_stats.q as f32);
                st.codec_kbit = Some(dvd_stats.bits as f32 / 1e3);
            } else if vcd {
                // MPEG-1 符号化・多重化・セクター・復号を encode にまとめて数える
                st.codec_q = Some(vcd_stats.q as f32);
                st.codec_kbit = Some(vcd_stats.bits as f32 / 1e3);
            } else {
                let cs = pipeline.codec_stats();
                st.codec_q = cs.map(|c| c.q);
                st.codec_kbit = cs.map(|c| c.bits as f32 / 1e3);
            }
            stage_sum = [0.0; 7];
            window_start = Instant::now();
            window_count = 0;
        }
        // 一時停止中の描き直しは 1 フィールドずつ進める (2 フィールドで両方の偶奇が新しくなる)
        if paused {
            frozen_fields = frozen_fields.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最新フレームの (幅, 高さ) を待って返す
    fn wait_size(engine: &Engine, want: (u32, u32)) -> (u32, u32) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut got = (0, 0);
        while Instant::now() < deadline {
            {
                let slot = engine.shared.frame.lock().unwrap();
                if slot.bytes.len() >= 24 {
                    let w = u32::from_le_bytes(slot.bytes[8..12].try_into().unwrap());
                    let h = u32::from_le_bytes(slot.bytes[12..16].try_into().unwrap());
                    got = (w, h);
                }
            }
            if got == want {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        got
    }

    /// 統計の更新間隔を変えると、エンジンが統計を書き換える間隔も変わる
    #[test]
    fn stats_update_interval_follows_setting() {
        let engine = Engine::start();
        let deadline = Instant::now() + Duration::from_secs(5);
        while engine.shared.stats.lock().unwrap().fields_per_sec == 0.0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        engine.shared.set_stats_interval(100);
        let mut last = f32::NAN;
        let mut changes = 0;
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(2) {
            let v = engine.shared.stats.lock().unwrap().fields_per_sec;
            if v != last {
                changes += 1;
                last = v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(changes >= 8, "100 ms の間隔で 2 秒間に {changes} 回しか更新されない");
    }

    /// GUI からテレビ方式を切り替えると、出力の大きさが方式に合わせて変わる (テストパターン入力)
    #[test]
    fn switching_standard_changes_output_size() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.standard = rarvs_ntsc::TvStandard::Pal;
        engine.set_params(p.clone());
        assert_eq!(wait_size(&engine, (922, 576)), (922, 576));
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);

        p.standard = rarvs_ntsc::TvStandard::Ntsc;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// 一時停止中でもパラメータの変更が画面に反映される (再生状態だけ作って ffmpeg 無しで検証)
    #[test]
    fn params_apply_while_paused() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        // 動画ファイルを開いて一時停止した状態にする
        engine.shared.playback.lock().unwrap().duration = Some(10.0);
        engine.set_paused(true).unwrap();
        assert!(engine.shared.playback_info().paused);

        let frame_id = || engine.shared.frame.lock().unwrap().id;
        let idle = frame_id();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(frame_id(), idle, "一時停止中は描き直さない");

        // パラメータを変えると、止めているフレームを描き直す
        engine.set_params(Params::default());
        let deadline = Instant::now() + Duration::from_secs(5);
        while frame_id() == idle && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(frame_id() > idle, "一時停止中にパラメータが反映されない");
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);
    }

    fn frame_aspect(engine: &Engine) -> (u32, u32) {
        let slot = engine.shared.frame.lock().unwrap();
        (
            u32::from_le_bytes(slot.bytes[16..20].try_into().unwrap()),
            u32::from_le_bytes(slot.bytes[20..24].try_into().unwrap()),
        )
    }

    /// 4:3 の全経路を 16:9 へ引き伸ばすと 854×480 になり、表示の縦横比も 16:9 になる。
    #[test]
    fn switching_screen_aspect_stretches_to_16_9() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
        assert_eq!(frame_aspect(&engine), (4, 3));

        let mut p = Params::default();
        p.output.screen_aspect = rarvs_ntsc::params::ScreenAspect::SixteenNine;
        engine.set_params(p.clone());
        assert_eq!(wait_size(&engine, (854, 480)), (854, 480));
        assert_eq!(frame_aspect(&engine), (16, 9));

        p.output.screen_aspect = rarvs_ntsc::params::ScreenAspect::Native;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
        assert_eq!(frame_aspect(&engine), (4, 3));
    }

    /// 16:9 の DVD を 4:3・縦横比を保つで見ると、上下に黒帯の入った 640×480 になる
    /// (4:3 テレビでのレターボックス)。
    #[test]
    fn dvd_16_9_letterboxes_on_4_3() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.dvd.enabled = true;
        p.dvd.bitrate_kbps = 3000.0;
        p.dvd.aspect = rarvs_dvdvideo::DvdAspect::SixteenNine;
        p.output.screen_aspect = rarvs_ntsc::params::ScreenAspect::FourThree;
        p.output.aspect_mode = rarvs_ntsc::params::AspectMode::Fit;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (640, 480)), (640, 480));
        assert_eq!(frame_aspect(&engine), (4, 3));

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut content = false;
        while Instant::now() < deadline {
            let slot = engine.shared.frame.lock().unwrap();
            if slot.bytes.len() >= 24 + 640 * 480 * 4 {
                let rows = |y0: usize, y1: usize| &slot.bytes[24 + y0 * 640 * 4..24 + y1 * 640 * 4];
                let top = rows(0, 20).iter().all(|&b| b == 0 || b == 255);
                let middle = rows(220, 260).iter().any(|&b| b > 32);
                if top && middle {
                    content = true;
                    break;
                }
            }
            drop(slot);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(content, "letterbox did not render");
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);
    }

    /// DVD-Video を有効にすると MPEG-2 の経路に切り替わり、プレビューが 754×480 のまま更新される。
    #[test]
    fn switching_dvd_uses_mpeg2_path() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.dvd.enabled = true;
        p.dvd.bitrate_kbps = 3000.0;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !engine.shared.stats.lock().unwrap().dvd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.dvd, "DVD path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert!(st.codec_q.is_some());
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.dvd.enabled = false;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(10);
        while engine.shared.stats.lock().unwrap().dvd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!engine.shared.stats.lock().unwrap().dvd);
    }

    /// DVD-Video の映像コーデックを MPEG-1 に切り替えても経路が動き続ける。
    #[test]
    fn switching_dvd_mpeg1_keeps_path() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.dvd.enabled = true;
        p.dvd.video = rarvs_dvdvideo::DvdVideoCodec::Mpeg1;
        p.dvd.bitrate_kbps = 1856.0;
        p.dvd.b_frames = 2;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !engine.shared.stats.lock().unwrap().dvd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.dvd, "DVD MPEG-1 path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// Video CD を有効にすると MPEG-1 の経路に切り替わり、プレビューが 754×480 のまま更新される。
    #[test]
    fn switching_vcd_uses_mpeg1_path() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.vcd.enabled = true;
        p.vcd.bitrate_kbps = 1152.0;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !engine.shared.stats.lock().unwrap().vcd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.vcd, "Video CD path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert!(st.codec_q.is_some());
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.vcd.enabled = false;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(10);
        while engine.shared.stats.lock().unwrap().vcd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!engine.shared.stats.lock().unwrap().vcd);
    }

    /// LaserDisc を有効にすると CAV の経路に切り替わり、CAV のピクチャ表示が出る。
    #[test]
    fn switching_ld_uses_ld_path() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.ld.enabled = true;
        engine.set_params(p.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !engine.shared.stats.lock().unwrap().ld && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.ld, "LD path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert!(st.ld_label.starts_with("CAV #"), "label: {}", st.ld_label);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        p.standard = rarvs_ntsc::TvStandard::Pal;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (922, 576)), (922, 576));
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.ld);
        assert_eq!(st.error, None);
    }

    /// CED を有効にすると CED の経路に切り替わり、再生時間の分が出る。
    #[test]
    fn switching_ced_uses_ced_path() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.ced.enabled = true;
        p.ced.disc.start_minutes = 12.0;
        engine.set_params(p.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !engine.shared.stats.lock().unwrap().ced && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.ced, "CED path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert_eq!(st.ced_label, "12");

        p.standard = rarvs_ntsc::TvStandard::Pal;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (922, 576)), (922, 576));
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.ced);
        assert_eq!(st.error, None);
    }

    /// `dvd.gpu` を有効にすると、GPU が使える環境では画素処理を GPU で行う (無ければ CPU のまま)。
    #[test]
    fn switching_dvd_gpu_reports_backend() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));

        let mut p = Params::default();
        p.dvd.enabled = true;
        p.dvd.gpu = true;
        p.dvd.bitrate_kbps = 3000.0;
        engine.set_params(p);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !engine.shared.stats.lock().unwrap().dvd && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let st = engine.shared.stats.lock().unwrap().clone();
        assert!(st.dvd, "DVD path did not start: {st:?}");
        assert_eq!(st.error, None);
        assert_eq!(st.dvd_gpu, dvd_gpu().is_some(), "backend: {st:?}");
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// CRT シェーダーを有効にすると、プレビューが画面の高さ (4:3 の正方画素) で描かれ、元の画像も付く。
    /// GPU と slang プリセットが必要: `VHS_TEST_SLANGP=.../crt-royale.slangp cargo test -p rarvs-gui -- --ignored`
    #[test]
    #[ignore]
    fn crt_shader_renders_at_viewport_size() {
        let preset = std::env::var("VHS_TEST_SLANGP").expect("VHS_TEST_SLANGP");
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
        engine.shared.viewport_height.store(900, Ordering::Relaxed);
        let mut p = Params::default();
        p.crt.enabled = true;
        p.crt.preset = preset.clone();
        engine.set_params(p.clone());
        let deadline = Instant::now() + Duration::from_secs(60);
        while wait_size(&engine, (1200, 900)) != (1200, 900) && Instant::now() < deadline {}
        let info = engine.shared.crt_info.lock().unwrap().clone();
        assert_eq!(info.error, None);
        assert!(!info.params.is_empty());
        assert_eq!(wait_size(&engine, (1200, 900)), (1200, 900));
        {
            let slot = engine.shared.frame.lock().unwrap();
            assert_eq!(slot.bytes.len(), 24 + 1200 * 900 * 4 + 8 + 754 * 480 * 4);
            // 真っ黒ではない
            let mean = slot.bytes[24..24 + 1200 * 900 * 4]
                .iter()
                .map(|&b| b as u64)
                .sum::<u64>()
                / (1200 * 900 * 4);
            assert!(mean > 40, "mean {mean}");
        }

        // パラメータの上書き (存在しない名前は無視される) と無効化
        let first = info.params.iter().find(|q| q.min != q.max).unwrap();
        p.crt.params.insert(first.id.clone(), first.max);
        p.crt.params.insert("no_such_param".into(), 1.0);
        engine.set_params(p.clone());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);
        p.crt.enabled = false;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// ウィンドウ (タイトルに日本語) を映像と音声ごと取り込んで録画できる。
    /// 表示のある Windows と ffplay が必要: `cargo test -p rarvs-gui window_recording -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn window_recording_has_audio() {
        let title = "VHSテスト窓";
        let mut player = std::process::Command::new("ffplay")
            .args([
                "-loglevel",
                "quiet",
                "-window_title",
                title,
                "-volume",
                "5",
                "-f",
                "lavfi",
            ])
            .arg("testsrc=size=640x480:rate=30[out0];sine=frequency=440[out1]")
            .spawn()
            .expect("ffplay");
        std::thread::sleep(Duration::from_secs(2));
        let engine = Engine::start();
        let spec = SourceSpec::Stream(StreamSpec::Window {
            title: title.into(),
            hwnd: None,
            capture_audio: true,
            monitor_audio: false,
            crop_x: 0,
            crop_y: 0,
            crop_width: 0,
            crop_height: 0,
            scaling: Default::default(),
            fit: Default::default(),
        });
        let r = engine.open(spec);
        let out = std::env::temp_dir().join("vhs_test_window_rec.mp4");
        let rec = r.and_then(|_| {
            std::thread::sleep(Duration::from_millis(500));
            engine.start_recording(out.clone())?;
            std::thread::sleep(Duration::from_secs(3));
            engine.stop_recording()
        });
        let stats = engine.shared.stats.lock().unwrap().clone();
        let _ = player.kill();
        rec.unwrap();
        println!("{} fps, error {:?}", stats.fields_per_sec, stats.error);
        assert_eq!(stats.error, None);
        assert!(stats.fields_per_sec > 50.0, "{}", stats.fields_per_sec);
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,duration",
                "-of",
                "compact",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout);
        println!("{text}");
        assert!(
            text.contains("codec_type=video") && text.contains("codec_type=audio"),
            "{text}"
        );
    }

    /// 送信元の絵を取り込んで処理し、NDI / Spout へ出すところまで通す
    fn through_engine(spec: SourceSpec, kind: crate::outputs::OutputKind) -> Engine {
        let engine = Engine::start();
        engine.open(spec).unwrap();
        let info = engine.shared.outputs.start(kind, "RARVS engine test", true).unwrap();
        println!("{info:?}");
        engine
    }

    /// GPU と ffmpeg が必要: `cargo test -p rarvs-gui spout -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn spout_through_engine() {
        use crate::livein::LiveSource;
        use crate::outputs::{OutputKind, Sink, VideoInfo};
        let mut tx = crate::spout::Sender::create("RARVS engine source").unwrap();
        let info = VideoInfo { width: 1280, height: 720, aspect: (16, 9), rate: (60, 1) };
        let red = [220u8, 30, 30, 255].repeat(1280 * 720);
        tx.video(&info, &red).unwrap();
        let spec = SourceSpec::Stream(StreamSpec::Spout {
            name: tx.name(),
            scaling: Default::default(),
            fit: Default::default(),
        });
        let engine = through_engine(spec, OutputKind::Spout);
        let name = engine.shared.outputs.list()[0].name.clone();
        let t = Instant::now();
        let mut rx = None;
        let mut last = None;
        while t.elapsed() < Duration::from_secs(5) {
            tx.video(&info, &red).unwrap();
            if rx.is_none() {
                rx = crate::spout::Receiver::open(&name).ok();
            }
            last = rx.as_mut().and_then(|r| r.latest()).or(last);
            std::thread::sleep(Duration::from_millis(16));
        }
        let stats = engine.shared.stats.lock().unwrap().clone();
        let f = last.expect("絵が出てこない");
        let c = &f.data[(240 * 640 + 320) * 4..][..4];
        println!("{}x{} 中央 BGRA {c:?}, {} fps, {:?}", f.width, f.height, stats.fields_per_sec, stats.error);
        assert_eq!((f.width, f.height), (640, 480));
        assert!(c[2] > 120 && c[0] < 110 && c[1] < 110, "赤くない: {c:?}");
        assert_eq!(stats.error, None);
        engine.shared.outputs.stop_all();
        assert!(!crate::spout::list_senders().iter().any(|s| s.name == name));
    }

    /// NDI ランタイムと ffmpeg が必要: `cargo test -p rarvs-gui ndi -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ndi_through_engine() {
        use crate::livein::LiveSource;
        use crate::outputs::{OutputKind, Sink, VideoInfo};
        let find = |part: &str| {
            let t = Instant::now();
            loop {
                if let Some(n) = crate::ndi::list_sources().unwrap().into_iter().find(|n| n.contains(part)) {
                    return n;
                }
                assert!(t.elapsed() < Duration::from_secs(15), "{part} が見つからない");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let source = std::thread::spawn(move || {
            let mut tx = crate::ndi::Sender::create("RARVS engine source").unwrap();
            let info = VideoInfo { width: 1280, height: 720, aspect: (16, 9), rate: (60, 1) };
            let red = [220u8, 30, 30, 255].repeat(1280 * 720);
            let start = Instant::now();
            let mut n = 0usize;
            while !s2.load(Ordering::Relaxed) {
                tx.video(&info, &red).unwrap();
                let due = (start.elapsed().as_secs_f64() * 48000.0) as usize;
                let block: Vec<f32> = (n..due)
                    .flat_map(|i| [(i as f32 % 48000.0 * 440.0 * std::f32::consts::TAU / 48000.0).sin() * 0.3; 2])
                    .collect();
                n = due;
                tx.audio(&block);
                std::thread::sleep(Duration::from_millis(16));
            }
        });
        let spec = SourceSpec::Stream(StreamSpec::Ndi {
            name: find("RARVS engine source"),
            capture_audio: true,
            monitor_audio: false,
            scaling: Default::default(),
            fit: Default::default(),
        });
        let engine = through_engine(spec, OutputKind::Ndi);
        let out = find("RARVS engine test");
        let mut video = crate::ndi::VideoReceiver::open(&out).unwrap();
        let mut audio = crate::ndi::AudioReceiver::open(&out).unwrap();
        let (mut last, mut heard) = (None, Vec::new());
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(6) {
            audio.read(&mut heard, 10);
            last = video.latest().or(last);
        }
        let stats = engine.shared.stats.lock().unwrap().clone();
        engine.shared.outputs.stop_all();
        stop.store(true, Ordering::Relaxed);
        source.join().unwrap();
        let f = last.expect("絵が出てこない");
        let c = &f.data[(240 * 640 + 320) * 4..][..4];
        let tail = &heard[heard.len().saturating_sub(48000)..];
        let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len().max(1) as f32).sqrt();
        println!(
            "{}x{} 中央 RGBA {c:?}, 音声 {} サンプル rms {rms}, {} fps, {:?}",
            f.width, f.height, heard.len() / 2, stats.fields_per_sec, stats.error
        );
        assert_eq!((f.width, f.height), (640, 480));
        assert!(c[0] > 120 && c[1] < 110 && c[2] < 110, "赤くない: {c:?}");
        assert!(heard.len() / 2 > 3 * 48000 && rms > 0.02);
        assert_eq!(stats.error, None);
    }

    /// MUSE の経路を有効にすると 1122×1032 の復号フレームが出て、切ると方式の大きさに戻る
    #[test]
    fn switching_muse_changes_output_size() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
        let mut p = Params::default();
        p.muse.enabled = true;
        engine.set_params(p.clone());
        let deadline = Instant::now() + Duration::from_secs(60);
        while wait_size(&engine, (1122, 1032)) != (1122, 1032) && Instant::now() < deadline {}
        assert_eq!(wait_size(&engine, (1122, 1032)), (1122, 1032));
        {
            let st = engine.shared.stats.lock().unwrap();
            assert_eq!(st.error, None);
        }
        // 真っ黒ではない (カラーバーが通っている)
        {
            let slot = engine.shared.frame.lock().unwrap();
            let px = &slot.bytes[24..];
            let mean = px.iter().map(|&b| b as u64).sum::<u64>() / px.len() as u64;
            assert!(mean > 60, "mean {mean}");
        }
        p.muse.enabled = false;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// W-VHS の経路を有効にしても 1122×1032 (16:9) のフレームが出て、カラーバーが通る
    #[test]
    fn switching_wvhs_changes_output_size() {
        let engine = Engine::start();
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
        let mut p = Params::default();
        p.wvhs.enabled = true;
        engine.set_params(p.clone());
        let deadline = Instant::now() + Duration::from_secs(60);
        while wait_size(&engine, (1122, 1032)) != (1122, 1032) && Instant::now() < deadline {}
        assert_eq!(wait_size(&engine, (1122, 1032)), (1122, 1032));
        {
            let st = engine.shared.stats.lock().unwrap();
            assert_eq!(st.error, None);
        }
        {
            let slot = engine.shared.frame.lock().unwrap();
            let px = &slot.bytes[24..];
            let mean = px.iter().map(|&b| b as u64).sum::<u64>() / px.len() as u64;
            assert!(mean > 60, "mean {mean}");
        }
        p.wvhs.enabled = false;
        engine.set_params(p);
        assert_eq!(wait_size(&engine, (754, 480)), (754, 480));
    }

    /// GUI から送られる JSON (snake_case) で PAL を受け取れる
    #[test]
    fn params_json_accepts_pal() {
        let p: Params = serde_json::from_str(r#"{"standard":"pal"}"#).unwrap();
        assert_eq!(p.standard, rarvs_ntsc::TvStandard::Pal);
    }

    /// 映像入力の配置を変えると、開いている動画を開き直して配置が変わる。ffmpeg が必要:
    /// `cargo test -p rarvs-gui changing_input_fit -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn changing_input_fit_reopens_the_file() {
        let path = std::env::temp_dir().join(format!("vhs_test_fit_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=white:size=320x180:rate=30:duration=5",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());

        // 出力フレームの 1 行の平均 (まだフレームがなければ None)
        let row_mean = |engine: &Engine, y: usize| -> Option<u64> {
            let slot = engine.shared.frame.lock().unwrap();
            if slot.bytes.len() < 24 {
                return None;
            }
            let w = u32::from_le_bytes(slot.bytes[8..12].try_into().unwrap()) as usize;
            let h = u32::from_le_bytes(slot.bytes[12..16].try_into().unwrap()) as usize;
            let px = &slot.bytes[24..];
            if y >= h || px.len() < w * h * 4 {
                return None;
            }
            // RGBA (アルファは除く)
            let row = &px[y * w * 4..(y + 1) * w * 4];
            Some(
                row.chunks_exact(4)
                    .map(|p| p[..3].iter().map(|&b| b as u64).sum::<u64>())
                    .sum::<u64>()
                    / (w * 3) as u64,
            )
        };
        let wait_row = |engine: &Engine, y: usize, pred: &dyn Fn(u64) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(m) = row_mean(engine, y) {
                    if pred(m) {
                        return m;
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "行 {y} が期待した明るさにならない"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        };

        let engine = Engine::start();
        engine
            .open(SourceSpec::Stream(StreamSpec::File {
                path: path.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();
        // 引き伸ばし: 16:9 の白が上端まで届く
        wait_row(&engine, 0, &|m| m > 200);

        // アスペクト比を保つ: 上端が黒くなり、中央は白のまま
        let mut p = Params::default();
        p.source.fit = rarvs_ntsc::params::SourceFit::Contain;
        engine.set_params(p.clone());
        wait_row(&engine, 0, &|m| m < 10);
        wait_row(&engine, 240, &|m| m > 200);
        // 帯の色を変えると (少し待って) 開き直す
        p.source.bars.color.0 = [128; 3];
        engine.set_params(p.clone());
        wait_row(&engine, 0, &|m| (90..170).contains(&m));
        // 切り落とし: 帯がなくなる
        p.source.fit = rarvs_ntsc::params::SourceFit::Cover;
        engine.set_params(p);
        wait_row(&engine, 0, &|m| m > 200);
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);
        let _ = std::fs::remove_file(&path);
    }

    /// 取り込んだ信号のファイルを、方式の違う設定・ディスクの経路のままでも復号して再生でき、止めた絵・シーク・書き出しも動く
    #[test]
    fn signal_file_playback() {
        use rarvs_signalfile::{Levels, SignalKind};
        let tv = rarvs_ntsc::timing::TvStandard::Pal.spec();
        let dir = std::env::temp_dir().join(format!("rarvs_signal_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("capture.s16");
        // 前半が赤、後半が青の 3 秒
        {
            let mut p = Params { standard: tv.kind, ..Params::default() };
            (p.tape.enabled, p.camera.enabled) = (false, false);
            let mut source = Pipeline::new(p);
            let mut writer = raw_writer(tv, &path, SampleFormat::S16Le).unwrap();
            let (w, h) = tv.image_size();
            for i in 0..150 {
                let mut f = RgbFrame::new(w, h);
                let color = if i < 75 { [180, 20, 20] } else { [20, 20, 180] };
                f.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&color));
                source.process_field(&f);
                writer.write_field(source.composite()).unwrap();
            }
            std::io::Write::flush(&mut writer.into_inner()).unwrap();
        }
        let mut spec = rarvs_signalfile::inspect(&path).unwrap().spec;
        (spec.kind, spec.standard, spec.levels) = (SignalKind::Composite, tv.kind, Levels::Auto);
        spec.sample_rate = RawWriter::<Vec<u8>>::rate_for(tv, 1);

        let bytes = signal::preview(&spec, &Params::default(), 0.5).unwrap();
        let head = 4 + u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&bytes[4..head]).unwrap();
        assert_eq!(bytes.len() - head, tv.image_size().0 * tv.image_size().1 * 4, "{json}");
        assert!(json["quality"]["lines"].as_f64().unwrap() > 0.99, "{json}");

        let engine = Engine::start();
        let mut p = Params::default();
        (p.dvd.enabled, p.tape.enabled) = (true, true);
        engine.set_params(p);
        let color = || {
            let slot = engine.shared.frame.lock().unwrap();
            let w = u32::from_le_bytes(slot.bytes[8..12].try_into().unwrap()) as usize;
            let h = u32::from_le_bytes(slot.bytes[12..16].try_into().unwrap()) as usize;
            // 両方のフィールドの行を見る
            [h / 2, h / 2 + 1].map(|y| slot.bytes[24 + (y * w + w / 2) * 4..][..3].to_vec())
        };
        let red = |c: &[Vec<u8>; 2]| c.iter().all(|c| c[0] > 130 && c[2] < 70);
        let blue = |c: &[Vec<u8>; 2]| c.iter().all(|c| c[2] > 130 && c[0] < 70);
        let info = || engine.shared.playback_info();

        engine.open(SourceSpec::Signal { spec: Box::new(spec.clone()), start: 0.0 }).unwrap();
        assert!((info().duration.unwrap() - 3.0).abs() < 0.01);
        let size = (tv.image_size().0 as u32, tv.image_size().1 as u32);
        assert_eq!(wait_size(&engine, size), size);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!info().paused && red(&color()), "{:?} {:?}", info(), color());
        assert!(engine.shared.stats.lock().unwrap().signal.is_some_and(|q| q.lines > 0.99 && q.vsync));

        // 早送りはできないと伝え、再生は続ける
        assert!(engine.set_tape_mode(TapeMode::Cue).is_err());

        engine.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let at = info().position;
        assert!(info().paused && red(&color()), "{at} {:?}", color());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(info().position, at);

        // 止めたままシーク
        engine.seek(2.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !blue(&color()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(blue(&color()) && info().paused, "{:?}", color());

        // 終わりまで再生すると、最後の絵で止まる
        engine.set_paused(false).unwrap();
        std::thread::sleep(Duration::from_millis(1600));
        assert!(info().paused && (info().position - 3.0).abs() < 0.05 && blue(&color()), "{:?} {:?}", info(), color());
        assert!(engine.shared.stats.lock().unwrap().error.is_none());

        // 停止した画面からも、もう一度頭から再生できる
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.seek(0.2).unwrap();
        engine.set_tape_mode(TapeMode::Play).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(!info().paused && red(&color()), "{:?} {:?}", info(), color());

        // 復号した信号の書き出し
        let output = dir.join("out.s8");
        export_signal(&spec, &output, Params::default(), &AtomicBool::new(false), |_| {}).unwrap();
        let written = std::fs::metadata(&output).unwrap().len() as f64 / RawWriter::<Vec<u8>>::rate_for(tv, 2);
        assert!((2.8..3.01).contains(&written), "{written}");
        assert!(export_signal(&spec, &path, Params::default(), &AtomicBool::new(false), |_| {}).is_err());

        // ほかの入力に替えると、元の設定に戻る
        engine.set_params(Params::default());
        engine.open(SourceSpec::Pattern).unwrap();
        let (w, h) = Params::default().tv().image_size();
        assert_eq!(wait_size(&engine, (w as u32, h as u32)), (w as u32, h as u32));
        assert!(info().duration.is_none() && engine.shared.stats.lock().unwrap().signal.is_none());
        drop(engine);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 動画ファイルの再生位置・一時停止・シークが動く。ffmpeg / ffprobe が必要:
    /// `cargo test -p rarvs-gui file_playback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_playback_pause_and_seek() {
        let path = std::env::temp_dir().join(format!("vhs_test_playback_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x240:rate=30:duration=5",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=5",
                "-c:v",
                "mpeg4",
                "-q:v",
                "2",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = Engine::start();
        let info = || engine.shared.playback_info();
        engine
            .open(SourceSpec::Stream(StreamSpec::File {
                path: path.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();
        let duration = info().duration.expect("長さが取れない");
        assert!((duration - 5.0).abs() < 0.3, "{duration}");

        // 開くと再生が進む
        std::thread::sleep(Duration::from_millis(600));
        let i = info();
        assert!(!i.paused);
        assert!(i.position > 0.2 && i.position < 2.5, "{}", i.position);

        // 一時停止すると位置が止まる
        engine.set_paused(true).unwrap();
        let p = info().position;
        assert!(info().paused);
        std::thread::sleep(Duration::from_millis(400));
        assert!((info().position - p).abs() < 0.05, "{p} → {}", info().position);

        // 一時停止中でもパラメータを変えると、止めているフレームを描き直す
        let frame_id = || engine.shared.frame.lock().unwrap().id;
        let idle = frame_id();
        engine.set_params(Params::default());
        let deadline = Instant::now() + Duration::from_secs(5);
        while frame_id() == idle && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(frame_id() > idle, "一時停止中にパラメータが反映されない");
        assert!(info().paused);

        // 一時停止中のシークは位置だけ動かす (シーク先の 1 フレームを、両方のフィールドぶん出す)
        let before = frame_id();
        engine.seek(3.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while frame_id() < before + 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            frame_id() >= before + 2,
            "シークで片方のフィールドしか出ていない: {} → {}",
            before,
            frame_id()
        );
        let i = info();
        assert!(i.paused);
        assert!((i.position - 3.0).abs() < 0.1, "{}", i.position);

        // 再開すると 3 秒から進む
        engine.set_paused(false).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let i = info();
        assert!(!i.paused);
        assert!(i.position > 3.2 && i.position < 4.3, "{}", i.position);

        // 終わりまで行くと止まる
        engine.seek(4.8).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        let i = info();
        assert!(i.paused, "{}", i.position);
        assert!((i.position - duration).abs() < 0.1, "{}", i.position);

        let _ = std::fs::remove_file(&path);
    }

    /// 読めない動画ファイルは、エラーと ffmpeg のログを画面に出す。ffmpeg が必要:
    /// `cargo test -p rarvs-gui unreadable_file_reports_log -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn unreadable_file_reports_log() {
        let path = std::env::temp_dir().join(format!("vhs_test_bad_{}.mp4", std::process::id()));
        std::fs::write(&path, b"not a video").unwrap();
        let engine = Engine::start();
        engine
            .open(SourceSpec::Stream(StreamSpec::File {
                path: path.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut error = None;
        while Instant::now() < deadline {
            if let Some(e) = engine.shared.stats.lock().unwrap().error.clone() {
                error = Some(e);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_file(&path);
        let error = error.expect("エラーが出ない");
        println!("{error}");
        assert!(error.starts_with("入力が終了しました"), "{error}");
        assert!(
            error.len() > "入力が終了しました: ".len() + 4,
            "ffmpeg のログが無い: {error}"
        );
    }

    /// 動画ファイルを最後まで再生したら、エラーではなく一時停止になる。
    /// ffmpeg / ffprobe が必要: デジタルスチルで一時停止し、止めた絵が動かないことを見る。
    /// `VHS_TRICK_OUT` にフォルダを渡すと画像を残す
    ///
    /// `cargo test -p rarvs-gui digital_still_holds -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn digital_still_holds() {
        use rarvs_ntsc::params::{Connection, DigitalStill, HeadSet};
        let path = std::env::temp_dir().join(format!("vhs_test_digital_still_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args("-hide_banner -loglevel error -y -f lavfi -i testsrc2=size=640x480:rate=60000/1001:duration=30 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p".split(' '))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let out = std::env::var_os("VHS_TRICK_OUT").map(PathBuf::from);
        let engine = Engine::start();
        let mut p = Params::default();
        (p.tape.enabled, p.encoder.enabled) = (true, true);
        p.output.connection = Connection::SVideo;
        p.deck.heads = HeadSet::Two;
        p.timecode.enabled = true;
        engine.set_params(p.clone());
        engine
            .open(SourceSpec::Stream(StreamSpec::File { path: path.clone(), looped: false, realtime: true, start: 0.0, fit: Default::default() }))
            .unwrap();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let shot = |name: &str| {
            let bytes = engine.shared.frame.lock().unwrap().bytes.clone();
            let n = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let (w, h) = (n(8), n(12));
            let img = bytes[24..24 + (w * h * 4) as usize].to_vec();
            if let Some(d) = &out {
                image::RgbaImage::from_raw(w, h, img.clone()).unwrap().save(d.join(format!("{name}.png"))).unwrap();
            }
            img
        };
        // 時間を空けた 2 枚の差
        let motion = |name: &str| {
            let a = shot(name);
            wait(400);
            let b = shot(name);
            a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
        };
        wait(3000);
        shot("play");
        let mut result = Vec::new();
        for mode in [DigitalStill::Off, DigitalStill::Field, DigitalStill::Frame] {
            p.deck.digital_still = mode;
            engine.set_params(p.clone());
            wait(300);
            engine.set_tape_mode(TapeMode::Still).unwrap();
            wait(1000);
            result.push(motion(&format!("still_{mode:?}")));
            engine.set_tape_mode(TapeMode::Play).unwrap();
            wait(1500);
        }
        engine.set_tape_mode(TapeMode::Cue).unwrap();
        wait(1000);
        engine.set_tape_mode(TapeMode::Still).unwrap();
        wait(2500);
        result.push(motion("still_after_cue"));
        println!("止めた絵の動き (なし、フィールド、フレーム、早送りの後): {result:.3?}");
        drop(engine);
        let _ = std::fs::remove_file(&path);
        assert!(result[0] > 1.0 && result[1..].iter().all(|m| *m < 0.2), "{result:?}");
    }

    /// ffmpeg / ffprobe が必要:
    /// 早送り・巻き戻し・スチルを切り替える。`VHS_TRICK_IN` に動画、`VHS_TRICK_OUT` にフォルダを渡すと画像を残す
    ///
    /// `cargo test -p rarvs-gui tape_trick_play -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tape_trick_play() {
        let made = std::env::temp_dir().join(format!("vhs_test_trick_{}.mp4", std::process::id()));
        let path = std::env::var_os("VHS_TRICK_IN").map(PathBuf::from).unwrap_or_else(|| {
            let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
                .args("-hide_banner -loglevel error -y -f lavfi -i testsrc=size=640x480:rate=30:duration=60 -f lavfi -i sine=frequency=440:duration=60 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p -c:a aac -shortest".split(' '))
                .arg(&made)
                .status()
                .unwrap();
            assert!(status.success());
            made.clone()
        });
        let out = std::env::var_os("VHS_TRICK_OUT").map(PathBuf::from);
        let engine = Engine::start();
        let mut p = Params::default();
        p.tape.enabled = true;
        p.encoder.enabled = true;
        // フォントなどは OSD の設定を使う (フォントがなければ内蔵のもの)
        p.osd.font = "C:/Windows/Fonts/msgothic.ttc".into();
        p.timecode.enabled = true;
        (p.vbi.enabled, p.vbi.vitc) = (true, true);
        engine.set_params(p.clone());
        engine
            .open(SourceSpec::Stream(StreamSpec::File { path, looped: false, realtime: true, start: 0.0, fit: Default::default() }))
            .unwrap();
        let info = || engine.shared.playback_info();
        let shot = |name: &str| {
            let i = info();
            // 保存に時間が掛かるので写してから鍵を離す (握ったままだとエンジンが止まる)
            let bytes = engine.shared.frame.lock().unwrap().bytes.clone();
            let n = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            println!("{name}: {:?} {:.2} s, {} fields/s", i.mode, i.position, engine.shared.stats.lock().unwrap().fields_per_sec);
            if let Some(d) = &out {
                let (w, h) = (n(8), n(12));
                image::RgbaImage::from_raw(w, h, bytes[24..24 + (w * h * 4) as usize].to_vec())
                    .unwrap()
                    .save(d.join(format!("{name}.png")))
                    .unwrap();
            }
        };
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        // 最適化なしのビルドではフォントの読み込みに数秒かかる
        wait(5000);
        shot("0_play");
        // 録画は切り替えても途切れない (音声は無音で続く)
        let rec = std::env::temp_dir().join(format!("vhs_test_trick_rec_{}.mp4", std::process::id()));
        engine.start_recording(rec.clone()).unwrap();
        let recording = Instant::now();

        // 早送り: 9 倍で進む
        engine.set_tape_mode(TapeMode::Cue).unwrap();
        for k in 0..5 {
            wait(150);
            shot(&format!("1_cue_start{k}"));
        }
        wait(700);
        let (a, t) = (info().position, Instant::now());
        wait(2000);
        shot("2_cue");
        let speed = (info().position - a) / t.elapsed().as_secs_f64();
        assert!((speed - 9.0).abs() < 1.5, "{speed}");

        // 焼き込んだタイムコードは、ノイズバーを境に別のフレームのものになる
        p.timecode.burn = true;
        p.timecode.format = "<color=yellow>{hh}時{mm}分{ss}秒{sep}{ff}\\nREC</color>".into();
        p.osd.scale = 3;
        p.timecode.position = rarvs_ntsc::params::TimecodePosition::BottomRight;
        (p.timecode.margin_x, p.timecode.margin_y) = (40, 60);
        engine.set_params(p.clone());
        wait(300);
        shot("2_cue_burn");
        // スチル: 止まって、位置を保つ
        engine.set_tape_mode(TapeMode::Still).unwrap();
        wait(1000);
        let i = info();
        shot("3_still");
        wait(300);
        assert!(i.paused && (info().position - i.position).abs() < 1e-6);

        // 巻き戻し
        engine.set_tape_mode(TapeMode::Review).unwrap();
        wait(1500);
        shot("4_review");
        let (a, t) = (info().position, Instant::now());
        wait(1000);
        let speed = (info().position - a) / t.elapsed().as_secs_f64();
        assert!((speed + 9.0).abs() < 1.5, "{speed}");

        // 再生に戻る: 走行が落ち着いたら普通の再生に引き継ぎ、位置は実時間で進む
        engine.set_tape_mode(TapeMode::Play).unwrap();
        for k in 0..5 {
            wait(100);
            shot(&format!("5_resume{k}"));
        }
        let (a, t) = (info().position, Instant::now());
        let deadline = Instant::now() + Duration::from_secs(8);
        while engine.shared.playback.lock().unwrap().trick.is_some() && Instant::now() < deadline {
            wait(5);
        }
        println!("handoff after {:?}", t.elapsed());
        assert!(engine.shared.playback.lock().unwrap().playing(), "普通の再生に戻らない");
        wait(1000);
        let gap = (info().position - a) - t.elapsed().as_secs_f64();
        shot("6_play");
        let (still_recording, error) = {
            let st = engine.shared.stats.lock().unwrap();
            (st.recording.is_some(), st.error.clone())
        };
        assert!(still_recording, "録画が止まった: {error:?}");
        let recorded = recording.elapsed().as_secs_f64();
        engine.stop_recording().unwrap();
        let length = probe_duration(&rec).unwrap();
        println!("recorded {recorded:.2} s → {length:.2} s");
        assert!((length - recorded).abs() < 0.5);
        if out.is_none() {
            let _ = std::fs::remove_file(&rec);
        } else {
            println!("REC {}", rec.display());
        }
        assert!(gap.abs() < 0.15, "{gap}");

        // ヘッドを変えたスチルと、シークしたあとのスチル
        engine.set_tape_mode(TapeMode::Still).unwrap();
        p.deck.heads = rarvs_ntsc::tape::deck::HeadSet::Two;
        engine.set_params(p.clone());
        wait(600);
        shot("7_still_two");
        p.deck.heads = Default::default();
        engine.set_params(p.clone());
        engine.seek(3.0).unwrap();
        wait(900);
        shot("8_still_seek");
        assert!((info().position - 3.0).abs() < 0.1, "{}", info().position);

        // 巻き戻しは頭で止まる
        engine.set_tape_mode(TapeMode::Review).unwrap();
        wait(1500);
        let i = info();
        assert!(i.paused && i.position < 0.1, "{i:?}");

        // テープの経路から外れると普通の一時停止に戻り、早送りは断る
        p.tape.enabled = false;
        engine.set_params(p);
        wait(1500);
        assert!(info().paused && engine.shared.playback.lock().unwrap().trick.is_none());
        assert!(engine.set_tape_mode(TapeMode::Cue).is_err());
        println!("error: {:?}", engine.shared.stats.lock().unwrap().error);
        drop(engine);
        let _ = std::fs::remove_file(&made);
    }

    /// 早送り・巻き戻しへの切り替えで処理時間が跳ねないかを測る。`VHS_TRICK_IN` に 60 秒ほどの動画を渡す
    ///
    /// `cargo test -p rarvs-gui tape_trick_spike -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tape_trick_spike() {
        let path = PathBuf::from(std::env::var_os("VHS_TRICK_IN").expect("VHS_TRICK_IN に動画を指定してください"));
        let engine = Engine::start();
        engine.shared.set_stats_interval(50);
        let mut p = Params::default();
        p.tape.enabled = true;
        p.encoder.enabled = true;
        engine.set_params(p);
        engine
            .open(SourceSpec::Stream(StreamSpec::File { path, looped: false, realtime: true, start: 0.0, fit: Default::default() }))
            .unwrap();
        // 区間ごとに、1 フィールドの処理時間の平均・最大 (と最大のときの各段) と、最も遅い速さ・テープの進みを出す
        let measure = |name: &str, ms: u64| {
            let (t0, a) = (Instant::now(), engine.shared.playback_info().position);
            let (mut sum, mut n, mut peak, mut slow) = (0.0, 0, [0.0f32; 7], f32::MAX);
            while t0.elapsed() < Duration::from_millis(ms) {
                std::thread::sleep(Duration::from_millis(25));
                let st = engine.shared.stats.lock().unwrap();
                let v = [st.camera_ms, st.encode_ms, st.tape_ms, st.rf_ms, st.decode_ms, st.capture_ms, st.crt_ms];
                let total: f32 = v.iter().sum();
                if total > peak.iter().sum() {
                    peak = v;
                }
                slow = slow.min(st.fields_per_sec);
                (sum, n) = (sum + total, n + 1);
            }
            let moved = (engine.shared.playback_info().position - a) / t0.elapsed().as_secs_f64();
            println!("{name:<8} avg {:6.2} ms  peak {:6.2} ms {peak:5.1?}  min {slow:5.1} fields/s  x{moved:.2}", sum / n as f32, peak.iter().sum::<f32>());
        };
        std::thread::sleep(Duration::from_secs(6));
        measure("play", 2000);
        for _ in 0..2 {
            engine.set_tape_mode(TapeMode::Cue).unwrap();
            measure("cue 0-1s", 1000);
            measure("cue", 2000);
            engine.set_tape_mode(TapeMode::Review).unwrap();
            measure("rev 0-1s", 1000);
            measure("rev", 1500);
        }
        engine.set_tape_mode(TapeMode::Play).unwrap();
        measure("resume", 3000);
    }

    /// `cargo test -p rarvs-gui file_playback_stops_cleanly_at_end -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn file_playback_stops_cleanly_at_end() {
        let path = std::env::temp_dir().join(format!("vhs_test_end_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=160x120:rate=30:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());

        let engine = Engine::start();
        engine
            .open(SourceSpec::Stream(StreamSpec::File {
                path: path.clone(),
                looped: false,
                realtime: true,
                start: 0.0,
                fit: Default::default(),
            }))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !engine.shared.playback_info().paused && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let i = engine.shared.playback_info();
        let error = engine.shared.stats.lock().unwrap().error.clone();
        let _ = std::fs::remove_file(&path);
        println!(
            "paused {}, position {:.3}, duration {:?}, error {:?}",
            i.paused, i.position, i.duration, error
        );
        assert!(i.paused, "再生が終わらない");
        assert_eq!(error, None);
    }

    /// 動作音が終わるまで再生を待たせる。スピーカーから小さく音が出る。
    /// 録画に AV1 を使うので、libsvtav1 の入った ffmpeg を `VHS_FFMPEG` で指定する。
    /// `cargo test -p rarvs-gui deck_sound_holds_playback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn deck_sound_holds_playback() {
        let path = std::env::temp_dir().join(format!("vhs_test_wait_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args("-hide_banner -loglevel error -y -f lavfi -i testsrc=size=640x480:rate=30:duration=60 -f lavfi -i sine=frequency=440:duration=60 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p -c:a aac -shortest".split(' '))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let engine = Engine::start();
        engine.shared.set_monitor_volume(0.1);
        let mut p = Params::default();
        (p.tape.enabled, p.encoder.enabled) = (true, true);
        engine.set_params(p.clone());
        let set = |enabled, volume, wait| *engine.shared.deck_sound.lock().unwrap() = DeckSoundSettings { enabled, volume, wait, ..Default::default() };
        let sleep = |s: f32| std::thread::sleep(Duration::from_secs_f32(s));
        let mode = || engine.shared.playback_info().mode;
        let open = || {
            let file = StreamSpec::File { path: path.clone(), looped: false, realtime: true, start: 0.0, fit: Default::default() };
            engine.open(SourceSpec::Stream(file)).unwrap();
        };
        // 停止の画面から動き出すまでの時間
        let held = |what: &str, range: std::ops::Range<f32>| {
            let t = Instant::now();
            while mode() == TapeMode::Stop {
                assert!(t.elapsed() < Duration::from_secs(10), "{what}: 始まらない");
                std::thread::sleep(Duration::from_millis(5));
            }
            let s = t.elapsed().as_secs_f32();
            println!("{what}: {s:.2} 秒 → {:?}", mode());
            assert!(range.contains(&s), "{what}: {s}");
        };
        let now = 0.0..0.4;
        set(true, 0.5, true);
        sleep(1.5);

        open();
        assert_eq!((mode(), engine.shared.playback_info().position), (TapeMode::Stop, 0.0));
        held("開く", 2.6..3.4);
        assert_eq!(mode(), TapeMode::Play);
        sleep(0.5);
        open();
        held("差し替え", 5.0..5.9);

        // 停止から。待っているあいだのシークは、始める位置だけを変える
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_tape_mode(TapeMode::Play).unwrap();
        sleep(0.3);
        engine.seek(20.0).unwrap();
        assert_eq!(mode(), TapeMode::Stop);
        held("停止から再生", 0.8..1.5);
        assert!((20.0..21.0).contains(&engine.shared.playback_info().position));
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_tape_mode(TapeMode::Cue).unwrap();
        held("停止から早送り", 1.2..1.9);
        assert_eq!(mode(), TapeMode::Cue);

        // もう一度の再生で切り上げ、一時停止で取り消す
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_paused(false).unwrap();
        engine.set_tape_mode(TapeMode::Play).unwrap();
        held("切り上げ", now.clone());
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_tape_mode(TapeMode::Play).unwrap();
        engine.set_tape_mode(TapeMode::Still).unwrap();
        sleep(2.0);
        assert_eq!(mode(), TapeMode::Stop, "取り消したのに始まった");

        // 待っているあいだに録画を始めると、すぐ再生して音声も録る
        engine.set_tape_mode(TapeMode::Play).unwrap();
        let rec = path.with_extension("rec.mp4");
        engine.start_recording(rec.clone()).unwrap();
        held("録画", now.clone());
        sleep(1.5);
        engine.stop_recording().unwrap();
        let info = std::process::Command::new(crate::ffmpeg::ffmpeg_path()).arg("-i").arg(&rec).output().unwrap();
        assert!(!cfg!(windows) || String::from_utf8_lossy(&info.stderr).contains("Audio:"), "音声が録れていない");

        // 待っているあいだに条件が外れたら、すぐ始める
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_tape_mode(TapeMode::Cue).unwrap();
        p.tape.enabled = false;
        engine.set_params(p.clone());
        held("経路から外す", now.clone());
        assert_eq!(mode(), TapeMode::Play);
        p.tape.enabled = true;
        engine.set_params(p.clone());
        sleep(0.3);

        // 待たない設定
        for (what, enabled, volume, wait) in [("待たせない", true, 0.5, false), ("音量 0", true, 0.0, true), ("無効", false, 0.5, true)] {
            set(enabled, volume, wait);
            engine.set_tape_mode(TapeMode::Stop).unwrap();
            engine.set_tape_mode(TapeMode::Play).unwrap();
            held(what, now.clone());
        }
        assert_eq!(engine.shared.stats.lock().unwrap().error, None);
        let _ = (std::fs::remove_file(&path), std::fs::remove_file(&rec));
    }

    fn ffmpeg(args: &str, path: &Path, more: &str) -> Vec<u8> {
        let mut c = std::process::Command::new(crate::ffmpeg::ffmpeg_path());
        let input = args.is_empty();
        c.args("-hide_banner -loglevel error -y".split(' ')).args(args.split_whitespace());
        if input {
            c.arg("-i").arg(path);
        }
        c.args(more.split_whitespace());
        let out = if input { c.arg("-") } else { c.arg(path) }.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    }

    /// 音声 (48 kHz モノラル)。音声がなければ空
    fn read_audio(path: &Path) -> Vec<f32> {
        let info = std::process::Command::new(crate::ffmpeg::ffmpeg_path()).arg("-i").arg(path).output().unwrap();
        if !String::from_utf8_lossy(&info.stderr).contains("Audio:") {
            return Vec::new();
        }
        let b = ffmpeg("", path, "-map 0:a -ac 1 -ar 48000 -f f32le");
        b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    }

    /// フィールドごとの平均の色
    fn read_colors(path: &Path) -> Vec<[u8; 3]> {
        let b = ffmpeg("", path, "-map 0:v -vf scale=1:1:flags=area -pix_fmt rgb24 -f rawvideo");
        b.chunks_exact(3).map(|c| c.try_into().unwrap()).collect()
    }

    fn level(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// LaserDisc と CED の書き出しで、長さと色が保たれることを確かめる。
    /// `cargo test -p rarvs-gui disc_exports -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn disc_exports() {
        use rarvs_ntsc::TvStandard;
        let name = |s: &str| std::env::temp_dir().join(format!("vhs_test_disc_{s}_{}.mp4", std::process::id()));
        let (input, out) = (name("in"), name("out"));
        ffmpeg("-f lavfi -i color=0x3060c0:size=640x480:rate=30:duration=1 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p", &input, "");
        for (ced, standard) in [(false, TvStandard::Ntsc), (true, TvStandard::Ntsc), (true, TvStandard::Pal)] {
            let mut p = Params { standard, ..Default::default() };
            (p.ld.enabled, p.ced.enabled) = (!ced, ced);
            let fmt = video_format(p.tv(), false);
            let spec = StreamSpec::File { path: input.clone(), looped: false, realtime: false, start: 0.0, fit: Default::default() };
            let stream = FrameStream::open(&spec, false, fmt).unwrap();
            let cancel = AtomicBool::new(false);
            // 同じ色の画をシミュレーターに直接通した、画面全体の平均
            let (w, h) = p.tv().image_size();
            let mut flat = rarvs_ntsc::VideoFrame::new(w, h);
            flat.data.chunks_exact_mut(3).for_each(|c| c.copy_from_slice(&[0x30, 0x60, 0xc0].map(|v| v as f32 / 255.0)));
            let mut direct = RgbaFrame::new(w, h);
            let mut ced_sim = CedSim::new(ced_format(p.tv()));
            let mut ld_sim = LdSim::new(ld_format(p.tv()));
            for n in 0..10 {
                let (parity, frame) = ((n & 1) as u8, n / 2);
                video_to_rgba(if ced { ced_sim.process(&flat, parity, frame, &p.ced, p.seed) } else { ld_sim.process(&flat, parity, frame, &p.ld, p.seed) }, &mut direct);
            }
            let want: [i32; 3] = std::array::from_fn(|i| {
                (direct.data.chunks_exact(4).map(|c| c[i] as u64).sum::<u64>() / (w * h) as u64) as i32
            });
            if ced {
                export_ced(stream, &out, None, None, p, &cancel, |_| ()).unwrap();
            } else {
                export_ld(stream, &out, None, None, p, &cancel, |_| ()).unwrap();
            }
            let video = read_colors(&out);
            let seconds = video.len() as f64 * fmt.rate.1 as f64 / fmt.rate.0 as f64;
            let c = video[video.len() / 2];
            println!("CED {ced} {standard:?}: {seconds:.3} 秒 {c:?} (直接 {want:?})");
            assert!((seconds - 1.0).abs() < 0.05);
            assert!(c.iter().zip(want).all(|(a, b)| (*a as i32 - b).abs() < 8), "{c:?} {want:?}");
        }
        let _ = [&input, &out].map(|p| std::fs::remove_file(p).unwrap());
    }

    /// 書き出したファイルで、動作音と、挿入から始めたときの映像と音声のずれを確かめる。
    /// `cargo test -p rarvs-gui deck_sound_in_exports -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn deck_sound_in_exports() {
        let dir = std::env::temp_dir();
        let name = |s: &str| dir.join(format!("vhs_test_export_{s}_{}.mp4", std::process::id()));
        let (input, silent, out) = (name("in"), name("silent"), name("out"));
        // 1 秒で、黒から白へ、無音から 1 kHz へ変わる 2 秒の動画
        ffmpeg("-f lavfi -i color=black:size=640x480:rate=30:duration=2,drawbox=c=white:t=fill:enable='gte(t,1)' -f lavfi -i aevalsrc=0.4*sin(2*PI*1000*t)*gte(t\\,1):s=48000:d=2 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p -c:a pcm_s16le -f mov", &input, "");
        ffmpeg("-f lavfi -i color=black:size=640x480:rate=30:duration=2 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p", &silent, "");
        let low_pass = std::cell::Cell::new(0.0);
        let run = |file: &Path, processed: bool, record: bool, export_insert: bool| {
            let mut p = Params::default();
            (p.tape.enabled, p.encoder.enabled, p.audio.enabled, p.deck.blue_back) = (true, true, processed, true);
            let fmt = video_format(p.tv(), false);
            let total = probe_duration(file).map(|d| (d * fmt.rate.0 as f64 / fmt.rate.1 as f64) as u64);
            let s = DeckSoundSettings { enabled: true, volume: 1.0, low_pass: low_pass.get(), wait: true, record, export_insert };
            let cancel = AtomicBool::new(false);
            let deck = DeckExport::new(s, &p, fmt.rate);
            assert_eq!(deck.is_some(), record);
            let sound = export_sound(file, &p, fmt.rate, total, deck.as_ref(), &cancel).unwrap();
            let spec = StreamSpec::File { path: file.into(), looped: false, realtime: false, start: 0.0, fit: Default::default() };
            let stream = FrameStream::open(&spec, false, fmt).unwrap();
            let lead = deck.map_or(0, |d| d.lead);
            let track = sound.track(file, &p);
            export_tape(stream, &out, track, None, lead, p, fmt, &cancel, |_| ()).unwrap();
            (read_colors(&out), read_audio(&out), lead as f32 * fmt.rate.1 as f32 / fmt.rate.0 as f32)
        };
        let field = 1001.0 / 60_000.0;
        for processed in [false, true] {
            let mut quiet = 0.0;
            for (record, insert) in [(false, true), (true, false), (true, true)] {
                let (video, audio, lead) = run(&input, processed, record, insert);
                let sec = |a: f32, b: f32| &audio[((lead + a) * 48_000.0) as usize..((lead + b) * 48_000.0) as usize];
                let white = video.iter().position(|c| c[0] > 120).unwrap() as f32 * field - lead;
                // 1 kHz の強さが半分を超える所
                let tone = audio.chunks_exact(240).position(|b| {
                    let (s, c) = b.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, v)| {
                        let a = std::f32::consts::TAU * i as f32 / 48.0;
                        (s + v * a.sin(), c + v * a.cos())
                    });
                    s.hypot(c) / 120.0 > 0.15
                }).unwrap() as f32 * 0.005 - lead;
                let (len, alen) = (video.len() as f32 * field - lead, audio.len() as f32 / 48_000.0 - lead);
                let hum = level(sec(0.3, 0.8));
                println!("音声処理 {processed} 動作音 {record} 挿入 {insert}: 冒頭 {lead:.3} 秒、映像 {len:.3}、音声 {alen:.3}、白 {white:.3}、1 kHz {tone:.3}、無音部 {hum:.5}");
                assert_eq!(lead > 2.0, record && insert);
                assert!((len - 2.0).abs() < 0.05 && (alen - len).abs() < 0.1, "長さ {len} {alen}");
                assert!((white - 1.0).abs() < 0.05 && (tone - 1.0).abs() < 0.05, "ずれ {white} {tone}");
                if record { assert!(hum > quiet * 1.5 + 0.001, "動作音がない") } else { quiet = hum }
                if record && insert {
                    // 冒頭は青い画面で、挿入と装填の音が鳴る
                    let intro = &video[10..(lead / field) as usize - 5];
                    assert!(intro.iter().all(|c| c[2] > 120 && c[0] < 90), "{:?}", &intro[..3]);
                    let l = [level(sec(-lead, 1.4 - lead)), level(sec(1.6 - lead, 2.9 - lead))];
                    println!("  挿入 {:.4} 装填 {:.4}", l[0], l[1]);
                    assert!(l.iter().all(|v| *v > 0.005));
                }
            }
            // 音声のない動画にも入る
            let (video, audio, lead) = run(&silent, processed, true, true);
            assert!((audio.len() as f32 / 48_000.0 - video.len() as f32 * field).abs() < 0.1);
            assert!(level(&audio[(lead * 48_000.0) as usize..]) > 0.001);
            assert!(run(&silent, processed, false, false).1.is_empty());
        }
        // ローパスは動作音だけに掛かる
        let high = |x: &[f32]| level(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        let open = run(&input, false, true, false).1;
        low_pass.set(500.0);
        let dull = run(&input, false, true, false).1;
        let (deck, tone) = ([&open, &dull].map(|x| high(&x[14_400..38_400])), [&open, &dull].map(|x| level(&x[57_600..86_400])));
        println!("ローパス: 動作音の高い音 {deck:.5?}、1 kHz {tone:.4?}");
        assert!(deck[1] < 0.4 * deck[0] && (tone[1] / tone[0] - 1.0).abs() < 0.05);
        let _ = [&input, &silent, &out].map(|p| std::fs::remove_file(p).unwrap());
    }

    /// 録画したファイルに、設定したときだけ動作音が入ることを確かめる (実時間、スピーカーは無音)。
    /// `cargo test -p rarvs-gui deck_sound_in_recordings -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn deck_sound_in_recordings() {
        let dir = std::env::temp_dir();
        let name = |s: &str| dir.join(format!("vhs_test_rec_{s}_{}.mp4", std::process::id()));
        let (sound, silent, out) = (name("sound"), name("silent"), name("out"));
        ffmpeg("-f lavfi -i testsrc=size=640x480:rate=30:duration=60 -f lavfi -i anullsrc=r=48000:cl=stereo -shortest -c:v mpeg4 -q:v 2 -pix_fmt yuv420p", &sound, "");
        ffmpeg("-f lavfi -i testsrc=size=640x480:rate=30:duration=60 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p", &silent, "");
        let engine = Engine::start();
        engine.shared.set_monitor_volume(0.0);
        let mut p = Params::default();
        (p.tape.enabled, p.encoder.enabled, p.audio.enabled) = (true, true, false);
        engine.set_params(p);
        let sleep = |s: f32| std::thread::sleep(Duration::from_secs_f32(s));
        for (what, file, record) in [("音声あり・オフ", &sound, false), ("音声あり・オン", &sound, true), ("音声なし・オフ", &silent, false), ("音声なし・オン", &silent, true)] {
            *engine.shared.deck_sound.lock().unwrap() = DeckSoundSettings { enabled: true, volume: 1.0, wait: false, record, ..Default::default() };
            let spec = StreamSpec::File { path: file.clone(), looped: false, realtime: true, start: 0.0, fit: Default::default() };
            engine.open(SourceSpec::Stream(spec)).unwrap();
            sleep(4.0);
            engine.start_recording(out.clone()).unwrap();
            sleep(1.5);
            engine.set_tape_mode(TapeMode::Cue).unwrap();
            sleep(1.5);
            engine.stop_recording().unwrap();
            let (video, audio) = (read_colors(&out).len() as f32 * 1001.0 / 60_000.0, read_audio(&out));
            let alen = audio.len() as f32 / 48_000.0;
            let l = if alen > 2.5 { [level(&audio[9600..62_400]), level(&audio[105_600..120_000])] } else { [0.0; 2] };
            println!("{what}: 映像 {video:.2} 秒、音声 {alen:.2} 秒、再生 {:.5}、早送り {:.5}", l[0], l[1]);
            assert_eq!(engine.shared.stats.lock().unwrap().error, None);
            assert!((2.6..3.4).contains(&video));
            if record {
                assert!((alen - video).abs() < 0.15);
                assert!(l[0] > 0.001 && l[1] > l[0]);
            } else {
                assert!(l[0].max(l[1]) < 1e-4);
                assert_eq!(audio.is_empty(), !cfg!(windows) || file == &silent);
            }
        }
        let _ = [&sound, &silent, &out].map(|p| std::fs::remove_file(p).unwrap());
    }

    #[test]
    fn deck_sound_follows_the_playback() {
        let ntsc = rarvs_ntsc::params::TvStandard::Ntsc.spec();
        let state = |p: &Playback, v| deck_state(mechanism(p, 1, false), v, ntsc, 1.5, 0.5);
        let mut p = Playback::default();
        assert_eq!(state(&p, None).mechanism, Mechanism::Empty);
        p.open(Some(10.0), true);
        let s = state(&p, None);
        assert_eq!((s.mechanism, s.motion.drum, s.motion.velocity), (Mechanism::Play, true, 1.0));
        assert!((s.motion.drum_hz - 29.97).abs() < 0.01);
        p.trick = Some(TapeMode::Review);
        assert_eq!(state(&p, Some(-8.5)).motion.velocity, -8.5);
        // 一時停止と、終わりまで再生した後はスチル (ドラムは回り続ける)
        p.pause();
        let s = state(&p, None);
        assert_eq!((s.mechanism, s.motion.drum, s.motion.velocity), (Mechanism::Still, true, 0.0));
        p.trick = Some(TapeMode::Stop);
        assert!(!state(&p, None).motion.drum);
        assert_eq!(mechanism(&p, 1, true).mechanism, Mechanism::Loading);
    }

    /// どの経路でも OSD が画面に出る。`OSD_ROUTES_OUT` を指定すると画面を保存する。
    /// `cargo test -p rarvs-gui osd_on_every_route -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn osd_on_every_route() {
        use rarvs_ntsc::params::{OsdContent, OsdElement, OsdMode, OsdText};
        let out = std::env::var_os("OSD_ROUTES_OUT").map(PathBuf::from);
        let engine = Engine::start();
        let shot = |p: &Params| {
            engine.set_params(p.clone());
            // 前の経路の絵が残らないよう、切り替わって落ち着いた後のフレームを取る
            std::thread::sleep(Duration::from_millis(2500));
            let from = engine.shared.frame.lock().unwrap().id;
            let t = Instant::now();
            while engine.shared.frame.lock().unwrap().id < from + 2 {
                assert!(t.elapsed() < Duration::from_secs(20), "フレームが来ない");
                std::thread::sleep(Duration::from_millis(20));
            }
            let b = engine.shared.frame.lock().unwrap().bytes.clone();
            let n = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
            (n(8), n(12), b[24..24 + (n(8) * n(12) * 4) as usize].to_vec())
        };
        type Set = fn(&mut Params);
        let routes: [(&str, Set); 8] = [
            ("ntsc", |_| ()),
            ("ld", |p| p.ld.enabled = true),
            ("ced", |p| p.ced.enabled = true),
            ("dvd", |p| p.dvd.enabled = true),
            ("dvd_wide", |p| (p.dvd.enabled, p.dvd.aspect) = (true, rarvs_dvdvideo::DvdAspect::SixteenNine)),
            ("vcd", |p| p.vcd.enabled = true),
            ("muse", |p| p.muse.enabled = true),
            ("wvhs", |p| p.wvhs.enabled = true),
        ];
        for (name, set) in routes {
            let mut p = Params::default();
            set(&mut p);
            let plain = shot(&p);
            p.osd.enabled = true;
            let text = |stage, y, s: &str| OsdElement {
                stage,
                x: 50.0,
                y,
                align: rarvs_ntsc::params::OsdAnchor::Center,
                font: "jiskan16".into(),
                bg: "#000080".into(),
                content: OsdContent::Text(OsdText { text: s.into() }),
                ..Default::default()
            };
            p.osd.markup = String::new();
            p.osd.elements = vec![text(OsdMode::Tape, 25.0, "録画 1995"), text(OsdMode::Direct, 65.0, "再生 PLAY")];
            let with = shot(&p);
            assert_eq!((plain.0, plain.1), (with.0, with.1));
            if let Some(d) = &out {
                image::RgbaImage::from_raw(with.0, with.1, with.2.clone()).unwrap().save(d.join(format!("{name}.png"))).unwrap();
            }
            // 文字のある帯だけが大きく変わる
            let changed = |y0: f32, y1: f32| {
                let row = with.0 as usize * 4;
                let r = (y0 * with.1 as f32) as usize * row..(y1 * with.1 as f32) as usize * row;
                let n = r.len() / 4;
                let d = |(a, b): (&[u8], &[u8])| (0..3).any(|k| a[k].abs_diff(b[k]) > 60);
                plain.2[r.clone()].chunks_exact(4).zip(with.2[r].chunks_exact(4)).filter(|&p| d(p)).count() as f32 / n as f32
            };
            let (tape, gap, direct) = (changed(0.2, 0.3), changed(0.4, 0.5), changed(0.6, 0.7));
            println!("{name}: {}x{} 入力側 {tape:.3} 間 {gap:.3} 出力側 {direct:.3}", with.0, with.1);
            assert!(tape > 0.05 && direct > 0.05 && gap < 0.04, "{name}");
        }
    }

    /// 停止 (ブルーバック) と、トラッキングのずれ・自動補正。`VHS_TRICK_OUT` を指定すると画面を保存する。
    /// `cargo test -p rarvs-gui tape_stop_and_tracking -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tape_stop_and_tracking() {
        let path = std::env::temp_dir().join(format!("vhs_test_stop_{}.mp4", std::process::id()));
        let status = std::process::Command::new(crate::ffmpeg::ffmpeg_path())
            .args("-hide_banner -loglevel error -y -f lavfi -i testsrc=size=640x480:rate=30:duration=60 -f lavfi -i sine=frequency=440:duration=60 -c:v mpeg4 -q:v 2 -pix_fmt yuv420p -c:a aac -shortest".split(' '))
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let out = std::env::var_os("VHS_TRICK_OUT").map(PathBuf::from);
        let engine = Engine::start();
        let mut p = Params::default();
        (p.tape.enabled, p.encoder.enabled) = (true, true);
        (p.deck.tracking_shift, p.deck.auto_tracking_s) = (1.0, 2.0);
        engine.set_params(p.clone());
        engine
            .open(SourceSpec::Stream(StreamSpec::File { path: path.clone(), looped: false, realtime: true, start: 0.0, fit: Default::default() }))
            .unwrap();
        let info = || engine.shared.playback_info();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        // 青い画素の割合
        let shot = |name: &str| {
            let i = info();
            let bytes = engine.shared.frame.lock().unwrap().bytes.clone();
            let n = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let (w, h) = (n(8), n(12));
            let px = &bytes[24..24 + (w * h * 4) as usize];
            let blue = px.chunks_exact(4).filter(|p| p[2] > 120 && p[0] < 90 && p[1] < 90).count() as f32 / (w * h) as f32;
            println!("{name}: {i:?} blue {blue:.2}");
            if let Some(d) = &out {
                image::RgbaImage::from_raw(w, h, px.to_vec()).unwrap().save(d.join(format!("{name}.png"))).unwrap();
            }
            blue
        };
        let settle = |name: &str| {
            let t = Instant::now();
            while !info().auto_tracking {
                assert!(t.elapsed() < Duration::from_secs(10), "{name}: 自動補正が始まらない");
                wait(10);
            }
            assert!(info().tracking.abs() > 0.3, "{name}: {:?}", info());
            wait(300);
            shot(&format!("{name}_shifted"));
            while info().auto_tracking {
                assert!(t.elapsed() < Duration::from_secs(30), "{name}: 自動補正が終わらない");
                wait(10);
            }
            assert!(info().tracking.abs() < 1e-3, "{name}: {:?}", info());
            wait(300);
            shot(&format!("{name}_locked"));
        };
        settle("0_load");

        // 停止: 位置を保ち、青一色になる。オプションを切ると黒
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_menu(Some("<pos=53,34><size=3><edge=black>STOP ￭</edge></size>".into()));
        wait(700);
        let at = info();
        assert!(at.mode == TapeMode::Stop && at.paused);
        assert!(shot("1_stop") > 0.9);
        wait(300);
        assert_eq!(info().position, at.position);
        p.deck.blue_back = false;
        engine.set_params(p.clone());
        wait(500);
        assert!(shot("2_stop_black") < 0.01);
        p.deck.blue_back = true;
        // 停止したままのシーク・テレビ方式や経路の切り替えでも、停止と青い画面は続く
        engine.seek(20.0).unwrap();
        p.dvd.enabled = true;
        engine.set_params(p.clone());
        wait(700);
        assert!(shot("3_stop_dvd") > 0.9);
        p.dvd.enabled = false;
        p.standard = rarvs_ntsc::params::TvStandard::Pal;
        engine.set_params(p.clone());
        wait(700);
        assert!(shot("4_stop_pal") > 0.9);
        assert!(info().mode == TapeMode::Stop && (info().position - 20.0).abs() < 1e-6);
        p.standard = Default::default();
        engine.set_params(p.clone());

        // 停止から早送り、そこから再生に戻すとまたずれる
        engine.set_tape_mode(TapeMode::Cue).unwrap();
        wait(1200);
        assert!(info().position > 23.0, "{:?}", info());
        shot("5_cue");
        engine.set_tape_mode(TapeMode::Play).unwrap();
        settle("6_resume");

        // 一時停止からの再開ではずれない
        engine.set_tape_mode(TapeMode::Still).unwrap();
        wait(400);
        engine.set_tape_mode(TapeMode::Play).unwrap();
        wait(300);
        assert!(!info().auto_tracking && info().tracking == 0.0);

        // テープを通さないときも、停止から一時停止・再生に移れる
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        p.tape.enabled = false;
        engine.set_params(p.clone());
        wait(300);
        engine.set_tape_mode(TapeMode::Still).unwrap();
        wait(500);
        assert!(info().mode == TapeMode::Still && shot("7_plain_still") < 0.9);
        engine.set_tape_mode(TapeMode::Stop).unwrap();
        engine.set_tape_mode(TapeMode::Play).unwrap();
        let a = info().position;
        wait(1500);
        assert!(info().mode == TapeMode::Play && info().position > a);
        drop(engine);
        let _ = std::fs::remove_file(&path);
    }
}
