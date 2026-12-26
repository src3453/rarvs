//! ffmpeg サブプロセスによる入出力。
//!
//! 入力 (カメラ / 動画) は ffmpeg にフィールド周波数 (MUSE ならフレーム周波数)・入力解像度・RGB24 まで変換させ、
//! 標準出力から生フレームを読む。出力 (録画) は RGBA の生フレームを標準入力へ流し込む。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use rarvs_core::aspect::{Backdrop, Matrix3};
use rarvs_hdr::{HdrConfig, HdrConverter, HdrFormat};
use rarvs_ntsc::{LinearFrame, RgbFrame, Standard};
use rarvs_ntsc::params::{BarColor, BarFill, SourceFit, SourceParams};

/// 入出力する映像の形式 (画像サイズ・周波数・表示の縦横比)。
/// テレビ方式 ([`Standard`]) のフィールドのほか、MUSE (ハイビジョン) のフレームにも使う
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    /// 画像の (幅, 高さ) [画素] (画素は正方とは限らない)
    pub size: (usize, usize),
    /// 周波数 (分子, 分母) [Hz]
    pub rate: (u32, u32),
    /// 表示の縦横比 (横, 縦)
    pub aspect: (u32, u32),
}

impl VideoFormat {
    /// テレビ方式の 1 フィールド (4:3)
    pub fn of(tv: &Standard) -> Self {
        Self {
            size: tv.image_size(),
            rate: tv.field_rate_ratio,
            aspect: (4, 3),
        }
    }

    /// ffmpeg に渡す周波数 (例: NTSC は "60000/1001")
    fn rate_arg(&self) -> String {
        let (n, d) = self.rate;
        format!("{n}/{d}")
    }

    /// 1 フレームの時間
    pub fn period(&self) -> std::time::Duration {
        let (n, d) = self.rate;
        std::time::Duration::from_nanos(1_000_000_000 * d as u64 / n as u64)
    }
}

/// 設定で選ばれた ffmpeg のパス (None なら内蔵 → PATH の順で探す)
static CUSTOM_FFMPEG: Mutex<Option<PathBuf>> = Mutex::new(None);

const EXE_SUFFIX: &str = if cfg!(windows) { ".exe" } else { "" };

/// 設定の ffmpeg パスを変える。空文字や None で既定 (内蔵) に戻す
pub fn set_custom_ffmpeg(path: Option<String>) {
    let p = path.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    *CUSTOM_FFMPEG.lock().unwrap() = p.map(PathBuf::from);
}

pub fn custom_ffmpeg() -> Option<PathBuf> {
    CUSTOM_FFMPEG.lock().unwrap().clone()
}

/// ビルドで同梱した実行ファイル (実行ファイルと同じフォルダー) を探す
fn bundled(name: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let p = dir.join(format!("{name}{EXE_SUFFIX}"));
    p.is_file().then_some(p)
}

/// Finder から起動したアプリの PATH には Homebrew などが入らないので、よくある場所を直接探す
fn well_known(name: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let in_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()));
    if in_path {
        return None;
    }
    ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// 使う ffmpeg: 設定 → 環境変数 VHS_FFMPEG → 同梱 → PATH 上の `ffmpeg` (macOS では Homebrew などの場所も)
pub fn ffmpeg_path() -> PathBuf {
    custom_ffmpeg()
        .or_else(|| std::env::var_os("VHS_FFMPEG").map(PathBuf::from))
        .or_else(|| bundled("ffmpeg"))
        .or_else(|| well_known("ffmpeg"))
        .unwrap_or_else(|| "ffmpeg".into())
}

/// 録画・書き出しの映像コーデック。既定は AV1 (LGPL 版 ffmpeg に入っている libsvtav1)。
/// H.264 は libx264 (GPL) が要るので、同梱の ffmpeg では使えない。GPL 版の ffmpeg を選んだときに選ぶ
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    Av1,
    H264,
}

impl VideoCodec {
    /// ffmpeg のエンコーダー名
    fn encoder(self) -> &'static str {
        match self {
            Self::Av1 => "libsvtav1",
            Self::H264 => "libx264",
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Av1 => &[
                "-c:v", "libsvtav1", "-preset", "10", "-crf", "24", "-pix_fmt", "yuv420p",
            ],
            Self::H264 => &[
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-pix_fmt", "yuv420p",
            ],
        }
    }
}

static VIDEO_CODEC: Mutex<VideoCodec> = Mutex::new(VideoCodec::Av1);

pub fn set_video_codec(c: VideoCodec) {
    *VIDEO_CODEC.lock().unwrap() = c;
}

/// 実際に使うコーデック。選んだほうのエンコーダーが ffmpeg に無ければ、もう一方にする
/// (PATH 上の ffmpeg には libsvtav1 の無いビルドもあり、そのまま起動すると録画がすぐ途切れる)
pub fn video_codec() -> VideoCodec {
    let want = *VIDEO_CODEC.lock().unwrap();
    let c = usable_codec(want, has_encoder);
    if c != want {
        let text = format!("{} が無いので {} で録画します", want.encoder(), c.encoder());
        crate::debuglog::push("rec", &text);
    }
    c
}

/// `want` のエンコーダーが無く、もう一方があればそちら。どちらも無ければ `want` のまま
fn usable_codec(want: VideoCodec, has: impl Fn(&str) -> bool) -> VideoCodec {
    let other = match want {
        VideoCodec::Av1 => VideoCodec::H264,
        VideoCodec::H264 => VideoCodec::Av1,
    };
    if !has(want.encoder()) && has(other.encoder()) { other } else { want }
}

/// 設定画面に出す ffmpeg の情報
#[derive(serde::Serialize)]
pub struct FfmpegInfo {
    /// いま使われるパス
    pub active: String,
    /// 設定で選ばれたパス (既定なら None)
    pub custom: Option<String>,
    /// 同梱の ffmpeg があるか
    pub bundled: bool,
    /// libx264 (H.264) を使えるか。自前の GPL 版 ffmpeg のときに true になる
    pub h264: bool,
    /// libsvtav1 (AV1) を使えるか
    pub av1: bool,
}

/// `ffmpeg -encoders` の結果を、パスごとに覚えておく
fn has_encoder(name: &str) -> bool {
    static CACHE: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());
    let path = ffmpeg_path();
    let mut cache = CACHE.lock().unwrap();
    let list = match cache.iter().find(|(p, _)| *p == path) {
        Some((_, l)) => l.clone(),
        None => {
            let l = command(&path)
                .args(["-hide_banner", "-encoders"])
                .stdin(Stdio::null())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            // 起動できなかったときは覚えない (パスを直したあとに調べ直せるように)
            if !l.is_empty() {
                cache.push((path.clone(), l.clone()));
            }
            l
        }
    };
    list.split_whitespace().any(|w| w == name)
}

pub fn ffmpeg_info() -> FfmpegInfo {
    FfmpegInfo {
        active: ffmpeg_path().display().to_string(),
        custom: custom_ffmpeg().map(|p| p.display().to_string()),
        bundled: bundled("ffmpeg").is_some(),
        h264: has_encoder("libx264"),
        av1: has_encoder("libsvtav1"),
    }
}

fn ffprobe_path() -> PathBuf {
    let ff = ffmpeg_path();
    match ff.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) => dir.join(format!("ffprobe{EXE_SUFFIX}")),
        None => "ffprobe".into(),
    }
}

pub(crate) fn command(program: &Path) -> Command {
    crate::debuglog::push("spawn", &program.display().to_string());
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// 先読み用: 通常より低い優先度で動かし、信号処理のスレッドから CPU を奪わないようにする
pub(crate) fn background_command(program: &Path) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut c = command(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // creation_flags は上書きなので、command と同じ CREATE_NO_WINDOW も付け直す
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    c
}

/// カメラの名前の一覧
#[cfg(target_os = "macos")]
pub fn list_cameras() -> Result<Vec<String>, String> {
    Ok(crate::maccap::list_cameras())
}

/// DirectShow のビデオデバイス名一覧
#[cfg(not(target_os = "macos"))]
pub fn list_cameras() -> Result<Vec<String>, String> {
    let out = command(&ffmpeg_path())
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .output()
        .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    Ok(text
        .lines()
        .filter(|l| l.trim_end().ends_with("(video)"))
        .filter_map(|l| {
            let s = l.find('"')?;
            let e = l.rfind('"')?;
            (e > s).then(|| l[s + 1..e].to_string())
        })
        .collect())
}

/// 動画の長さ [秒]。ffprobe が無いときは ffmpeg の `Duration:` 行から読む
pub fn probe_duration(path: &Path) -> Option<f64> {
    let out = command(&ffprobe_path())
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if let Some(d) = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok() {
        return Some(d);
    }
    // ffprobe だけが無い環境でも、ffmpeg の入力情報から長さを取る
    let out = command(&ffmpeg_path())
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .output()
        .ok()?;
    parse_duration_line(&String::from_utf8_lossy(&out.stderr))
}

/// ffmpeg のログにある `Duration: 00:01:23.45, ...` から秒を読む
fn parse_duration_line(text: &str) -> Option<f64> {
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with("Duration:"))?;
    let t = line.split_whitespace().nth(1)?.trim_end_matches(',');
    let mut parts = t.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

/// 入力ストリームが出すフレーム。HDR 映像はシーンリニアの f32 のまま運ぶ
pub enum StreamFrame {
    Rgb(RgbFrame),
    /// HDR 映像を Rec.709 のリニア光にしたもの (基準白 = 1.0、それを超える光も残す)
    Linear(LinearFrame),
}

impl StreamFrame {
    /// 8 bit の絵にする (HDR は基準白で打ち切る。HDR を扱えない経路向け)
    pub fn into_rgb(self) -> RgbFrame {
        match self {
            Self::Rgb(f) => f,
            Self::Linear(f) => f.to_rgb(),
        }
    }
}

/// 動画ファイルの映像が HDR (PQ / HLG) なら、その形式。ffprobe で `color_transfer` などを読む
pub fn probe_hdr(path: &Path) -> Option<HdrFormat> {
    let out = command(&ffprobe_path())
        .args([
            "-v", "error", "-select_streams", "v:0", "-show_entries",
            "stream=color_transfer,color_primaries", "-of", "default=nw=1",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let get = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
            .unwrap_or("")
    };
    HdrFormat::from_tags(get("color_transfer"), get("color_primaries"))
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum StreamSpec {
    Camera {
        device: String,
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<u32>,
        #[serde(default)]
        scaling: ScalingMethod,
        #[serde(default)]
        fit: SourceParams,
    },
    Window {
        title: String,
        /// 一覧で選んだウィンドウのハンドル (なければタイトルで探す)
        #[serde(default)]
        hwnd: Option<u64>,
        /// ウィンドウのアプリの音声も取り込む
        #[serde(default = "yes")]
        capture_audio: bool,
        /// 取り込んだ音声を (処理して) 既定の出力デバイスで鳴らす
        #[serde(default = "yes")]
        monitor_audio: bool,
        crop_x: u32,
        crop_y: u32,
        crop_width: u32,
        crop_height: u32,
        #[serde(default)]
        scaling: ScalingMethod,
        #[serde(default)]
        fit: SourceParams,
    },
    /// NDI のソース (ネットワーク)
    Ndi {
        name: String,
        #[serde(default = "yes")]
        capture_audio: bool,
        #[serde(default = "yes")]
        monitor_audio: bool,
        #[serde(default)]
        scaling: ScalingMethod,
        #[serde(default)]
        fit: SourceParams,
    },
    /// Spout の送信元 (同じ PC のアプリ。Windows のみ)
    Spout {
        name: String,
        #[serde(default)]
        scaling: ScalingMethod,
        #[serde(default)]
        fit: SourceParams,
    },
    File {
        path: PathBuf,
        #[serde(default)]
        looped: bool,
        #[serde(default = "yes")]
        realtime: bool,
        /// 読み始める位置 [秒]
        #[serde(default)]
        start: f64,
        #[serde(default)]
        fit: SourceParams,
    },
}

#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScalingMethod {
    Nearest,
    Bilinear,
    Bicubic,
    #[default]
    Area,
    Lanczos,
}

impl ScalingMethod {
    pub(crate) fn ffmpeg_flags(self) -> &'static str {
        match self {
            Self::Nearest => "neighbor",
            Self::Bilinear => "bilinear",
            Self::Bicubic => "bicubic",
            Self::Area => "area",
            Self::Lanczos => "lanczos",
        }
    }
}

/// 入力を目標の画像 (`size`、表示の縦横比 `aspect`) に合わせる ffmpeg のフィルタ。
/// `scaling` は拡大・縮小の補間方式。
///
/// 目標の画素は正方ではない (NTSC 754×480 で 4:3)。縦横比を保つときは、画素の縦横比
/// `p = aspect_w × h / (aspect_h × w)` を使って、入力の表示の縦横比 (`dar`) が目標の画素でも
/// 同じに見える大きさに収める。
///
/// 帯は `placement.bars` の色か、映像を画面いっぱいに広げてぼかしたもので塗る。`hdr` は HDR の入力の形式
/// (フィルタは PQ / HLG の符号のまま扱うので、帯の色と明るさも符号に直して渡す)。
pub(crate) fn scale_filter(
    placement: SourceParams,
    (w, h): (usize, usize),
    aspect: (u32, u32),
    scaling: ScalingMethod,
    hdr: Option<HdrFormat>,
) -> String {
    let flags = scaling.ffmpeg_flags();
    let p = aspect.0 as f64 * h as f64 / (aspect.1 as f64 * w as f64);
    let bars = placement.bars;
    // 帯より前の、映像を画面より小さく (同じ大きさまでに) するところ
    let picture = match placement.fit {
        SourceFit::Stretch => return format!("scale={w}:{h}:flags={flags}"),
        SourceFit::Cover => {
            return format!(
                "scale=w='max({w},round({h}*dar/{p:.6}))':h='max({h},round({w}*{p:.6}/dar))':flags={flags},\
                 crop={w}:{h}"
            );
        }
        SourceFit::Contain => format!(
            "scale=w='if(lte({h}*dar/{p:.6},{w}),{h}*dar/{p:.6},{w})':\
             h='if(lte({h}*dar/{p:.6},{w}),{h},{w}*{p:.6}/dar)':flags={flags}"
        ),
        SourceFit::Original => format!(
            "crop=w='min(iw,{w})':h='min(ih,{h})':x='max(0,(iw-{w})/2)':y='max(0,(ih-{h})/2)'"
        ),
    };
    let code = |rgb: [f64; 3]| match hdr {
        Some(f) => f.encode_rgb(rgb, &HdrConfig::default()),
        None => rgb,
    };
    if bars.fill == BarFill::Color {
        let pad = format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2");
        if bars.color == BarColor::default() {
            return format!("{picture},{pad}:color=black");
        }
        // YUV のまま塗ると行列の違いで色がずれるので、RGB にしてから塗る
        let format = if hdr.is_some() { "gbrp16le" } else { "gbrp" };
        let [r, g, b] = code(bars.color.0.map(|v| v as f64 / 255.0)).map(|v| (v * 255.0).round() as u8);
        return format!("{picture},format={format},{pad}:color=0x{r:02x}{g:02x}{b:02x}");
    }
    // ぼかしは正方画素の小さい画像で掛ける (大きくぼかすので見た目は変わらず、軽い)
    let bh = Backdrop::HEIGHT;
    let bw = (bh as f64 * aspect.0 as f64 / aspect.1 as f64).round() as usize;
    let sigma = bars.sigma() * bh as f32;
    // 明るさは、中間の灰色が狙いどおりになる符号の比にして掛ける
    let gain = code([bars.gain() as f64 * 0.5; 3])[0] / code([0.5; 3])[0];
    let [r, g, b] = bars.temp_gains().map(|t| t as f64 * gain);
    let mixer = |m: Matrix3| {
        let row = |out: char, m: [f32; 3]| format!("{out}r={:.4}:{out}g={:.4}:{out}b={:.4}", m[0], m[1], m[2]);
        format!("colorchannelmixer={}:{}:{}", row('r', m[0]), row('g', m[1]), row('b', m[2]))
    };
    // 係数の上限 (±2) を超えないように、色相と彩度は分けて掛ける
    let tone = format!(
        "{},{},lutrgb=r='clip(val*{r:.4},0,maxval)':g='clip(val*{g:.4},0,maxval)':b='clip(val*{b:.4},0,maxval)'",
        mixer(bars.hue_matrix()),
        mixer(bars.saturation_matrix()),
    );
    // overlay が 10 bit で扱えるのは YUV だけなので、HDR は両方を同じ行列で YUV にして重ねる
    let (rgb, join, overlay) = if hdr.is_some() {
        ("gbrp12le", ",scale=out_color_matrix=bt2020:out_range=tv,format=yuv444p10le", "yuv444p10")
    } else {
        ("gbrp", "", "gbrp")
    };
    format!(
        "split[pic][src];\
         [src]scale=w='max({bw},round({bh}*dar))':h='max({bh},round({bw}/dar))':flags=area,\
         crop={bw}:{bh},format={rgb},gblur=sigma={sigma:.3}:steps=3,{tone},scale={w}:{h}:flags=bicubic{join}[back];\
         [pic]{picture},format={rgb}{join}[front];\
         [back][front]overlay=(W-w)/2:(H-h)/2:format={overlay}"
    )
}

fn yes() -> bool {
    true
}

/// ffmpeg の標準エラーを読み続け、末尾を `tail` に残す。捨てるとパイプが詰まる
pub(crate) fn drain_stderr(stderr: ChildStderr, tail: Arc<Mutex<String>>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    crate::debuglog::push("ffmpeg", &line);
                    let mut e = tail.lock().unwrap();
                    e.push_str(&line);
                    // 末尾 2 KiB だけ残す (文字境界を壊さない)
                    if e.len() > 4096 {
                        let mut cut = e.len() - 2048;
                        while !e.is_char_boundary(cut) {
                            cut += 1;
                        }
                        e.drain(..cut);
                    }
                }
            }
        }
    })
}

/// 1 フレームぶん読む。`Ok(false)` はフレーム境界での終わり (残り 0 バイト)
pub(crate) fn read_frame(stdout: &mut impl Read, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match stdout.read(&mut buf[filled..]) {
            Ok(0) => {
                return if filled == 0 {
                    Ok(false) // フレーム境界で終わった
                } else {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "途中で切れたフレーム",
                    ))
                };
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// 再生時計で出す動画ファイルを先読みする量の上限 [枚] (約 2 秒) と [バイト]
const READ_AHEAD_FRAMES: usize = 120;
const READ_AHEAD_BYTES: usize = 128 << 20;

/// 1 枚 `frame_bytes` のフレームを何枚まで先読みするか
fn read_ahead(frame_bytes: usize) -> usize {
    (READ_AHEAD_BYTES / frame_bytes.max(1)).clamp(2, READ_AHEAD_FRAMES)
}

/// ffmpeg からフレームを読み出すストリーム
pub struct FrameStream {
    child: Option<Child>,
    pub rx: Receiver<StreamFrame>,
    /// 先に受け取っておいた最初のフレーム ([`Self::wait_first`])
    first: Option<StreamFrame>,
    _reader: Option<JoinHandle<()>>,
    /// 入力を止めるためのもの (ウィンドウキャプチャ)。捨てると止まる
    _guard: Option<Box<dyn Send>>,
    /// ffmpeg の出力がフレーム境界で終わった (最後まで読めた)
    eof: Arc<AtomicBool>,
    /// ffmpeg の標準エラーの末尾 (失敗の理由を画面に出すため)
    stderr: Arc<Mutex<String>>,
    stderr_reader: Option<JoinHandle<()>>,
    /// 再生時計で出す動画ファイルの開始位置 [秒]。Some なら `-re` を使わず、エンジンが再生時計に合わせて
    /// フレームを出す (ffmpeg の実時間待ちは起動の遅れや処理落ちのあとに追いつこうとして固まったり倍速になる)
    pub clock_start: Option<f64>,
    /// これまでに受け取ったフレーム数 (再生時計との突き合わせ用)
    pub frames: u64,
}

impl FrameStream {
    /// ffmpeg の出力がフレーム境界で終わった (最後まで読めた) か
    pub fn ended(&self) -> bool {
        self.eof.load(Ordering::Relaxed)
    }

    /// 最初のフレームが届くまで待つ (次の [`Self::recv_timeout`] で受け取れる)
    pub fn wait_first(&mut self) -> Result<(), String> {
        let f = self.rx.recv_timeout(std::time::Duration::from_secs(5));
        self.first = Some(f.map_err(|_| "フレームを読めません".to_string())?);
        Ok(())
    }

    pub fn recv_timeout(&mut self, t: std::time::Duration) -> Result<StreamFrame, RecvTimeoutError> {
        self.first.take().map_or_else(|| self.rx.recv_timeout(t), Ok)
    }

    /// 先読みして、まだ出していないフレームを全部取り出す (待たない)
    pub fn take_buffered(&mut self) -> Vec<StreamFrame> {
        self.first.take().into_iter().chain(self.rx.try_iter()).collect()
    }

    /// ffmpeg が最後に出力したログ (末尾)。プロセスの終了を少しだけ待ってから読む
    pub fn stderr_tail(&mut self) -> String {
        // 終了待ちで UI を固めないよう、少しだけ待って、まだなら読めた分だけ返す
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while self
            .stderr_reader
            .as_ref()
            .is_some_and(|t| !t.is_finished())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if self.stderr_reader.as_ref().is_some_and(|t| t.is_finished()) {
            if let Some(t) = self.stderr_reader.take() {
                let _ = t.join();
            }
        }
        self.stderr.lock().unwrap().trim().to_string()
    }

    /// `lossy` = true なら処理が追いつかないとき古いフレームを捨てる (ライブ向け)。
    /// フレームはテレビ方式 `tv` のフィールド周波数・画像サイズに変換して読み出す。
    /// ffmpeg 以外で作った入力から
    pub(crate) fn from_parts(rx: Receiver<StreamFrame>, guard: Box<dyn Send>) -> Self {
        Self {
            child: None,
            rx,
            first: None,
            _reader: None,
            _guard: Some(guard),
            eof: Arc::new(AtomicBool::new(false)),
            stderr: Arc::new(Mutex::new(String::new())),
            stderr_reader: None,
            clock_start: None,
            frames: 0,
        }
    }

    pub fn open(spec: &StreamSpec, lossy: bool, fmt: VideoFormat) -> Result<Self, String> {
        let (scaling, fit) = match spec {
            StreamSpec::Camera { scaling, fit, .. }
            | StreamSpec::Window { scaling, fit, .. }
            | StreamSpec::Ndi { scaling, fit, .. }
            | StreamSpec::Spout { scaling, fit, .. } => (*scaling, *fit),
            StreamSpec::File { fit, .. } => (ScalingMethod::Area, *fit),
        };
        #[cfg(windows)]
        if let StreamSpec::Window {
            title,
            hwnd,
            crop_x,
            crop_y,
            crop_width,
            crop_height,
            ..
        } = spec
        {
            let h = crate::wgc::resolve_window(title, *hwnd)?;
            return crate::wgc::open_stream(
                h,
                (*crop_x, *crop_y, *crop_width, *crop_height),
                scaling,
                fit,
                lossy,
                fmt,
            );
        }
        const WHOLE: (u32, u32, u32, u32) = (0, 0, 0, 0);
        #[cfg(target_os = "macos")]
        match spec {
            StreamSpec::Window { title, hwnd, crop_x, crop_y, crop_width, crop_height, .. } => {
                let input = crate::maccap::WindowCapture::open(title, *hwnd)?;
                let crop = (*crop_x, *crop_y, *crop_width, *crop_height);
                return crate::livein::open_stream(input, crop, scaling, fit, lossy, fmt);
            }
            // fps はカメラ任せ (フィールド周波数への変換は livein がする)
            StreamSpec::Camera { device, width, height, .. } => {
                let input = crate::maccap::Camera::open(device, width.zip(*height))?;
                return crate::livein::open_stream(input, WHOLE, scaling, fit, lossy, fmt);
            }
            _ => {}
        }
        if let StreamSpec::Ndi { name, .. } = spec {
            let input = crate::ndi::VideoReceiver::open(name)?;
            return crate::livein::open_stream(input, WHOLE, scaling, fit, lossy, fmt);
        }
        #[cfg(windows)]
        if let StreamSpec::Spout { name, .. } = spec {
            let input = crate::spout::Receiver::open(name)?;
            return crate::livein::open_stream(input, WHOLE, scaling, fit, lossy, fmt);
        }
        let (iw, ih) = fmt.size;
        let mut clock_start = None;
        // HDR の動画ファイルは 16 bit のまま受け取り、float のリニア光に変換する (トーンマップはしない)
        let hdr = match spec {
            StreamSpec::File { path, .. } => probe_hdr(path),
            _ => None,
        };
        if let Some(f) = hdr {
            crate::debuglog::push("hdr", &format!("HDR 入力: {f:?}"));
        }
        let mut cmd = command(&ffmpeg_path());
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        match spec {
            StreamSpec::Camera {
                device,
                width,
                height,
                fps,
                ..
            } => {
                cmd.args([
                    "-f",
                    "dshow",
                    "-rtbufsize",
                    "64M",
                    "-fflags",
                    "nobuffer",
                    "-flags",
                    "low_delay",
                ]);
                if let (Some(w), Some(h)) = (width, height) {
                    cmd.args(["-video_size", &format!("{w}x{h}")]);
                }
                if let Some(f) = fps {
                    cmd.args(["-framerate", &f.to_string()]);
                }
                cmd.arg("-i").arg(format!("video={device}"));
            }
            // Windows と macOS では上で livein に回している
            StreamSpec::Window { .. } => {
                return Err("ウィンドウキャプチャは Windows と macOS でのみ利用できます".into());
            }
            StreamSpec::Spout { .. } => {
                return Err("Spout は Windows でのみ利用できます".into());
            }
            StreamSpec::Ndi { .. } => unreachable!("上で livein に回している"),
            StreamSpec::File {
                path,
                looped,
                realtime,
                start,
                ..
            } => {
                if *start > 0.0 {
                    cmd.args(["-ss", &format!("{start:.3}")]);
                }
                if *realtime && !*looped {
                    clock_start = Some(*start);
                } else if *realtime {
                    cmd.arg("-re");
                }
                if *looped {
                    cmd.args(["-stream_loop", "-1"]);
                }
                cmd.arg("-i").arg(path);
            }
        }
        let vf = format!(
            "fps={},{}",
            fmt.rate_arg(),
            scale_filter(fit, fmt.size, fmt.aspect, scaling, hdr)
        );
        cmd.args([
            "-an",
            "-vf",
            &vf,
            "-pix_fmt",
            if hdr.is_some() { HdrFormat::FFMPEG_PIX_FMT } else { "rgb24" },
            "-f",
            "rawvideo",
            "-",
        ]);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
        let mut stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        // stderr を読み捨てないとパイプが詰まる。末尾はエラー表示に使う
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let stderr_reader = drain_stderr(stderr, stderr_tail.clone());

        // 再生時計で出す入力は、読み手が受け取るまで ffmpeg を待たせる (フレームを捨てない)
        let lossy = lossy && clock_start.is_none();
        // 復号の遅れを吸収し、早送りの出だしにも使えるように先読みしておく。書き出しは溜める意味がない
        let depth = if clock_start.is_some() {
            let sample = if hdr.is_some() { size_of::<f32>() } else { 1 };
            read_ahead(iw * ih * 3 * sample)
        } else {
            2
        };
        let (tx, rx) = sync_channel::<StreamFrame>(depth);
        let eof = Arc::new(AtomicBool::new(false));
        let eof_reader = eof.clone();
        let converter = hdr.map(|f| HdrConverter::new(f, HdrConfig::default()));
        let reader = std::thread::spawn(move || {
            let size = iw * ih * if converter.is_some() { 6 } else { 3 };
            let mut got_frame = false;
            loop {
                let mut buf = vec![0u8; size];
                match read_frame(&mut stdout, &mut buf) {
                    // フレーム境界で終わった = 最後まで読めた (1 枚も読めていなければ失敗)
                    Ok(false) => {
                        eof_reader.store(got_frame, Ordering::Relaxed);
                        break;
                    }
                    Ok(true) => {}
                    Err(_) => break,
                }
                got_frame = true;
                let frame = match &converter {
                    Some(c) => StreamFrame::Linear(c.convert_rgb48le(iw, ih, &buf).unwrap()),
                    None => StreamFrame::Rgb(RgbFrame::from_raw(iw, ih, buf).unwrap()),
                };
                let r = if lossy {
                    match tx.try_send(frame) {
                        Err(TrySendError::Disconnected(_)) => Err(()),
                        _ => Ok(()),
                    }
                } else {
                    tx.send(frame).map_err(|_| ())
                };
                if r.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child: Some(child),
            rx,
            first: None,
            _reader: Some(reader),
            _guard: None,
            eof,
            stderr: stderr_tail,
            stderr_reader: Some(stderr_reader),
            clock_start,
            frames: 0,
        })
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// 音声処理のサンプリング周波数
pub const AUDIO_RATE: u32 = 48000;

/// 動画ファイルの音声を 48 kHz ステレオ f32 で標準出力に流す ffmpeg。
/// `start` 秒から読み始める。読み手がパイプから読む速さでデコードが進むので、
/// 実時間の刻みは呼び出し側 (出力デバイス) が作る。
pub fn open_file_audio(path: &Path, start: f64, looped: bool) -> Result<Child, String> {
    let mut cmd = command(&ffmpeg_path());
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if start > 0.0 {
        cmd.args(["-ss", &format!("{start:.3}")]);
    }
    if looped {
        cmd.args(["-stream_loop", "-1"]);
    }
    cmd.arg("-i").arg(path);
    cmd.args(["-vn", "-ac", "2", "-ar", &AUDIO_RATE.to_string(), "-f", "f32le", "-"]);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg を起動できません: {e}"))
}

/// 入力の音声を 48 kHz ステレオ f32 にデコードし、`process` をかけて WAV (IEEE float) に書き出す。
///
/// `latency` サンプル (フレーム) ぶん頭を捨てて尻に無音を足し、処理の遅れを打ち消す。
/// 入力に音声がなければ `Ok(false)`。
pub fn process_audio(
    input: &Path,
    wav: &Path,
    latency: usize,
    cancel: &std::sync::atomic::AtomicBool,
    mut process: impl FnMut(&mut [f32]),
) -> Result<bool, String> {
    let mut child = command(&ffmpeg_path())
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(input)
        .args([
            "-vn",
            "-ac",
            "2",
            "-ar",
            &AUDIO_RATE.to_string(),
            "-f",
            "f32le",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
    let _stderr_reader = drain_stderr(
        child.stderr.take().unwrap(),
        Arc::new(Mutex::new(String::new())),
    );
    let mut stdout = child.stdout.take().unwrap();
    let file = std::fs::File::create(wav).map_err(|e| format!("一時ファイルを作れません: {e}"))?;
    let mut out = std::io::BufWriter::new(file);
    write_wav_header(&mut out, 0).map_err(|e| e.to_string())?;

    const CHUNK: usize = 4096; // フレーム
    let mut bytes = vec![0u8; CHUNK * 8];
    let mut samples = vec![0f32; CHUNK * 2];
    let mut skip = latency * 2;
    let mut written = 0u64;
    let mut write = |out: &mut std::io::BufWriter<std::fs::File>,
                     s: &[f32],
                     skip: &mut usize|
     -> std::io::Result<()> {
        let n = (*skip).min(s.len());
        *skip -= n;
        let s = &s[n..];
        for v in s {
            out.write_all(&v.to_le_bytes())?;
        }
        written += s.len() as u64;
        Ok(())
    };
    let mut total_in = 0u64;
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            return Err("キャンセルしました".into());
        }
        // 端数が出ないよう、読めた分だけ処理する (フレーム境界に揃える)
        let mut filled = 0;
        while filled < bytes.len() {
            match stdout.read(&mut bytes[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => return Err(e.to_string()),
            }
        }
        let frames = filled / 8;
        if frames == 0 {
            break;
        }
        total_in += frames as u64;
        let buf = &mut samples[..frames * 2];
        for (i, v) in buf.iter_mut().enumerate() {
            *v = f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        }
        process(buf);
        write(&mut out, buf, &mut skip).map_err(|e| e.to_string())?;
        if filled < bytes.len() {
            break;
        }
    }
    let _ = child.wait();
    if total_in == 0 {
        drop(out);
        let _ = std::fs::remove_file(wav);
        return Ok(false);
    }
    // 遅延線に残っている分を押し出す
    let mut tail = vec![0f32; latency * 2];
    process(&mut tail);
    write(&mut out, &tail, &mut skip).map_err(|e| e.to_string())?;

    let mut file = out.into_inner().map_err(|e| e.to_string())?;
    use std::io::Seek;
    file.seek(std::io::SeekFrom::Start(0))
        .map_err(|e| e.to_string())?;
    write_wav_header(&mut file, written * 4).map_err(|e| e.to_string())?;
    Ok(true)
}

/// 2ch / 32 bit float の WAV ヘッダ
pub(crate) fn write_wav_header(w: &mut impl Write, data_bytes: u64) -> std::io::Result<()> {
    let data = data_bytes.min(u32::MAX as u64 - 64) as u32;
    let (ch, bits) = (2u16, 32u16);
    let block = ch * bits / 8;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&3u16.to_le_bytes())?; // IEEE float
    w.write_all(&ch.to_le_bytes())?;
    w.write_all(&AUDIO_RATE.to_le_bytes())?;
    w.write_all(&(AUDIO_RATE * block as u32).to_le_bytes())?;
    w.write_all(&block.to_le_bytes())?;
    w.write_all(&bits.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data.to_le_bytes())
}

/// 映像だけのファイル `video` に音声 `audio` を多重化して `output` に書く (映像は再エンコードしない)
pub fn mux_audio(
    video: &Path,
    audio: &Path,
    output: &Path,
    kbps: u32,
    mono: bool,
) -> Result<(), String> {
    let mut cmd = command(&ffmpeg_path());
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(video)
        .arg("-i")
        .arg(audio)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            &format!("{}k", kbps.clamp(8, 512)),
            "-shortest",
        ]);
    if mono {
        cmd.args(["-ac", "1"]);
    }
    let out = cmd
        .arg(output)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "音声の多重化に失敗しました: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// 録画ファイルに多重化する音声
pub struct AudioTrack<'a> {
    pub path: &'a Path,
    /// AAC のビットレート [kbps]
    pub kbps: u32,
    pub mono: bool,
}

/// 処理結果を動画ファイルへ書き出す
pub struct Recorder {
    child: Child,
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<JoinHandle<()>>,
    pub path: PathBuf,
    /// 入力フレームの (幅, 高さ)
    pub size: (u32, u32),
}

impl Recorder {
    /// `audio` を指定するとその音声トラックを多重化する。
    /// 入力は `fmt` の周波数の RGBA。
    /// `square` が None なら `fmt` の画像サイズ (非正方画素) で、表示の縦横比に引き伸ばして書き出す。
    /// Some((幅, 高さ)) なら正方画素の画像 (CRT シェーダーの出力) としてそのまま書き出す
    pub fn start(
        path: &Path,
        audio: Option<AudioTrack<'_>>,
        fmt: VideoFormat,
        square: Option<(u32, u32)>,
    ) -> Result<Self, String> {
        let (ow, oh) = square.unwrap_or((fmt.size.0 as u32, fmt.size.1 as u32));
        let mut cmd = command(&ffmpeg_path());
        cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
        cmd.args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{ow}x{oh}"),
        ]);
        cmd.args(["-framerate", &fmt.rate_arg(), "-i", "-"]);
        if let Some(a) = audio {
            cmd.arg("-i").arg(a.path);
            let kbps = format!("{}k", a.kbps.clamp(8, 512));
            cmd.args([
                "-map",
                "0:v",
                "-map",
                "1:a?",
                "-c:a",
                "aac",
                "-b:a",
                &kbps,
                "-shortest",
            ]);
            if a.mono {
                cmd.args(["-ac", "1"]);
            }
        }
        if square.is_none() {
            // 正方画素 (NTSC なら 640x480、MUSE なら 1834x1032) にして書き出す
            let (ax, ay) = fmt.aspect;
            let dw = (oh * ax / ay + 1) & !1;
            cmd.args(["-vf", &format!("scale={dw}:{oh}:flags=bicubic,setsar=1")]);
        }
        cmd.args(video_codec().args());
        cmd.arg(path);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("ffmpeg を起動できません: {e}"))?;
        let mut stdin = child.stdin.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                crate::debuglog::push("ffmpeg rec", &line);
            }
        });
        let (tx, rx) = sync_channel::<Vec<u8>>(8);
        let writer = std::thread::spawn(move || {
            for f in rx {
                if stdin.write_all(&f).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            tx: Some(tx),
            writer: Some(writer),
            path: path.to_path_buf(),
            size: (ow, oh),
        })
    }

    pub fn push(&self, rgba: &[u8]) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send(rgba.to_vec()).is_ok())
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.tx.take();
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("ffmpeg が異常終了しました ({status})"))
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.tx.is_some() {
            self.tx.take();
            if let Some(w) = self.writer.take() {
                let _ = w.join();
            }
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// 先読みは約 2 秒ぶん。大きいフレームではメモリの上限で減らす
    #[test]
    fn read_ahead_is_bounded() {
        assert_eq!(read_ahead(754 * 480 * 3), 120);
        let hd = 1920 * 1080 * 3;
        assert!(read_ahead(hd) * hd <= READ_AHEAD_BYTES && read_ahead(hd) > 2);
        assert_eq!(read_ahead(usize::MAX), 2);
    }

    /// ffmpeg のログから長さを読む (ffprobe が無いときの代わり)
    #[test]
    fn duration_from_ffmpeg_log() {
        let log = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'x.mp4':\n\
                   \x20 Metadata:\n\
                   \x20   Duration: 00:01:23.45, start: 0.000000, bitrate: 1234 kb/s\n";
        assert!((parse_duration_line(log).unwrap() - 83.45).abs() < 1e-9);
        assert_eq!(parse_duration_line("  Duration: N/A, bitrate: N/A"), None);
        assert_eq!(parse_duration_line("no duration here"), None);
    }

    /// 映像入力の配置 (引き伸ばし / アスペクト比維持 / オリジナルサイズ)。ffmpeg が必要:
    /// `cargo test -p rarvs-gui input_fit -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn input_fit_stretch_contain_original() {
        let fmt = VideoFormat::of(rarvs_ntsc::TvStandard::Ntsc.spec());
        let dir = std::env::temp_dir();
        let wide = dir.join(format!("vhs_fit_wide_{}.mp4", std::process::id()));
        let small = dir.join(format!("vhs_fit_small_{}.mp4", std::process::id()));
        let make = |size: &str, path: &Path| {
            let status = command(&ffmpeg_path())
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("color=white:size={size}:rate=30:duration=1"),
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-y",
                ])
                .arg(path)
                .status()
                .unwrap();
            assert!(status.success());
        };
        make("320x180", &wide);
        make("320x240", &small);
        // 1 フレーム読み、行の平均を返す
        let open = |path: &Path, fit: SourceFit| {
            let spec = StreamSpec::File {
                path: path.to_path_buf(),
                looped: false,
                realtime: false,
                start: 0.0,
                fit: fit.into(),
            };
            let stream = FrameStream::open(&spec, false, fmt).unwrap();
            let f = stream
                .rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .into_rgb();
            assert_eq!((f.width, f.height), fmt.size);
            f
        };
        let row = |f: &RgbFrame, y: usize| {
            let row = &f.data[y * f.width * 3..(y + 1) * f.width * 3];
            row.iter().map(|&b| b as u64).sum::<u64>() / row.len() as u64
        };
        let mid = |f: &RgbFrame| f.data[(f.height / 2 * f.width + f.width / 2) * 3];
        let px = |f: &RgbFrame, x: usize, y: usize| f.data[(y * f.width + x) * 3];

        // 引き伸ばし: 16:9 でも上端まで白
        assert!(row(&open(&wide, SourceFit::Stretch), 0) > 200);
        // アスペクト比維持: 16:9 は上下が黒、中央は白 (4:3 の画面にレターボックス)
        let contain = open(&wide, SourceFit::Contain);
        assert!(row(&contain, 0) < 10, "上端が黒でない");
        assert!(row(&contain, contain.height / 2) > 200, "中央が白でない");
        // オリジナルサイズ: 320×240 を中央に置く (周囲は黒)
        let original = open(&small, SourceFit::Original);
        assert!(row(&original, 0) < 10, "上端が黒でない");
        assert!(px(&original, 5, original.height / 2) < 10, "左端が黒でない");
        assert!(mid(&original) > 200, "中央が白でない");
        let _ = std::fs::remove_file(&wide);
        let _ = std::fs::remove_file(&small);
    }

    /// 帯の色・ぼかし・切り落としのフィルタが、通常の映像でも HDR の符号でも同じ見た目になる。ffmpeg が必要:
    /// `cargo test -p rarvs-gui input_bars -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn input_bars_and_crop() {
        use rarvs_hdr::{Primaries, Transfer};
        let fmt = VideoFormat::of(rarvs_ntsc::TvStandard::Ntsc.spec());
        let (w, h) = fmt.size;
        // 16:9 の映像: 左右 1/16 が赤、残りが灰色 (符号は形式ごとに同じ色になる値)
        let run = |p: SourceParams, hdr: Option<HdrFormat>| -> RgbFrame {
            let c = |rgb: [f64; 3]| {
                let v = hdr.map_or(rgb, |f| f.encode_rgb(rgb, &HdrConfig::default())).map(|v| (v * 255.0).round() as u8);
                format!("0x{:02x}{:02x}{:02x}", v[0], v[1], v[2])
            };
            let (gray, red) = (c([0.5; 3]), c([0.8, 0.1, 0.1]));
            let tags = if hdr.is_some() { "scale=out_color_matrix=bt2020:out_range=tv,format=yuv420p10le," } else { "" };
            let vf = format!(
                "drawbox=0:0:40:360:{red}:fill,drawbox=600:0:40:360:{red}:fill,{tags}{}",
                scale_filter(p, fmt.size, fmt.aspect, ScalingMethod::Area, hdr)
            );
            let out = command(&ffmpeg_path())
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg(format!("color={gray}:s=640x360:d=1,format=gbrp"))
                .args(["-vf", &vf, "-frames:v", "1", "-pix_fmt"])
                .arg(if hdr.is_some() { HdrFormat::FFMPEG_PIX_FMT } else { "rgb24" })
                .args(["-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{vf}\n{}", String::from_utf8_lossy(&out.stderr));
            match hdr {
                Some(f) => {
                    let c = HdrConverter::new(f, HdrConfig::default());
                    c.convert_rgb48le(w, h, &out.stdout).unwrap().to_rgb()
                }
                None => RgbFrame::from_raw(w, h, out.stdout).unwrap(),
            }
        };
        let near = |f: &RgbFrame, x: usize, y: usize, want: [u8; 3], tol: u8, what: &str| {
            let got = &f.data[(y * w + x) * 3..][..3];
            assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= tol), "{what}: {got:?} != {want:?}");
        };
        for hdr in [
            None,
            Some(HdrFormat { transfer: Transfer::Pq, primaries: Primaries::Bt2020 }),
            Some(HdrFormat { transfer: Transfer::Hlg, primaries: Primaries::Bt2020 }),
        ] {
            let tol = if hdr.is_some() { 6 } else { 2 };
            let what = format!("{hdr:?}");
            for fit in [SourceFit::Contain, SourceFit::Original] {
                let mut p = SourceParams::from(fit);
                p.bars.color = BarColor([0x33, 0x66, 0x99]);
                let f = run(p, hdr);
                near(&f, w / 2, 3, [0x33, 0x66, 0x99], tol, &what);
                near(&f, w / 2, h / 2, [128; 3], tol, &what);
                p.bars.fill = BarFill::Blur;
                p.bars.brightness = 0.5;
                let f = run(p, hdr);
                near(&f, w / 2, 3, [64; 3], tol, &what);
                near(&f, w / 2, h / 2, [128; 3], tol, &what);
                p.bars.color_temp = 1.0;
                let f = run(p, hdr);
                assert!(f.data[(3 * w + w / 2) * 3] > f.data[(3 * w + w / 2) * 3 + 2] + 20, "{what}: 色温度");
                // 端の値でも ffmpeg が受け付ける
                (p.bars.saturation, p.bars.hue_deg, p.bars.brightness, p.bars.blur_pct) = (2.0, 135.0, 1.5, 10.0);
                run(p, hdr);
            }
            // 切り落とし: 左右の赤 (1/16 ずつ) は 1/8 の切り落としで消え、帯も出ない
            let f = run(SourceFit::Cover.into(), hdr);
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w / 2, h / 2), (w - 1, h - 1)] {
                near(&f, x, y, [128; 3], tol, &what);
            }
            // 引き伸ばしなら赤が残る
            assert!(run(SourceFit::Stretch.into(), hdr).data[1] < 60, "{what}");
        }
    }

    #[test]
    fn missing_encoder_falls_back_to_the_other() {
        use VideoCodec::{Av1, H264};
        let pick = |want, list: &[&str]| usable_codec(want, |n| list.contains(&n));
        assert_eq!(pick(Av1, &["libsvtav1", "libx264"]), Av1);
        assert_eq!(pick(H264, &["libsvtav1", "libx264"]), H264);
        assert_eq!(pick(Av1, &["libx264"]), H264);
        assert_eq!(pick(H264, &["libsvtav1"]), Av1);
        assert_eq!(pick(Av1, &[]), Av1);
    }

    #[test]
    #[ignore]
    fn export_audio_roundtrip() {
        let input = PathBuf::from(std::env::var("VHS_TEST_VIDEO").expect("VHS_TEST_VIDEO"));
        let dir = std::env::temp_dir();
        let wav = dir.join("vhs_test_audio.wav");
        let out = dir.join("vhs_test_out.mp4");
        let params = rarvs_ntsc::Params::default();
        let mut proc = rarvs_fx::audio::AudioProcessor::new(&params.audio, &params.audio_env(), AUDIO_RATE);
        let latency = proc.latency();
        let has = process_audio(&input, &wav, latency, &AtomicBool::new(false), |b| {
            proc.process(b)
        })
        .unwrap();
        assert!(has);
        let tv = params.tv();
        let rec = Recorder::start(
            &out,
            Some(AudioTrack {
                path: &wav,
                kbps: 64,
                mono: true,
            }),
            VideoFormat::of(tv),
            None,
        )
        .unwrap();
        let (ow, oh) = tv.image_size();
        let frame = vec![128u8; ow * oh * 4];
        for _ in 0..120 {
            assert!(rec.push(&frame));
        }
        rec.finish().unwrap();
        let probe = command(&ffprobe_path())
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,channels,bit_rate",
                "-of",
                "compact",
            ])
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout);
        println!("{text}");
        assert!(
            text.contains("codec_type=audio") && text.contains("channels=1"),
            "{text}"
        );
        let _ = std::fs::remove_file(&wav);
    }

    /// 環境変数 HDR_SAMPLE の HDR 動画を読み、float のリニア光になっているか確かめる
    #[test]
    fn hdr_file_becomes_linear() {
        let Some(path) = std::env::var_os("HDR_SAMPLE") else { return };
        let path = PathBuf::from(path);
        let hdr = probe_hdr(&path).expect("HDR と判定できない");
        println!("{hdr:?}");
        let tv = rarvs_ntsc::TvStandard::Ntsc.spec();
        let spec = StreamSpec::File {
            path,
            looped: false,
            realtime: false,
            start: 3.0,
            fit: SourceFit::Contain.into(),
        };
        let stream = FrameStream::open(&spec, false, VideoFormat::of(tv)).unwrap();
        let f = stream.rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        let StreamFrame::Linear(l) = f else { panic!("Linear のはず") };
        let max = l.data.iter().cloned().fold(0f32, f32::max);
        let mean = l.data.iter().sum::<f32>() / l.data.len() as f32;
        println!("max={max} mean={mean}");
        assert!(l.data.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(max > 1.0, "基準白を超える光が残っていない");
    }
}
