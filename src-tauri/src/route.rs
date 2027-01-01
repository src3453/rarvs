//! 経路 (MUSE・DVD・LaserDisc など) への入出力の変換と、GUI に渡す統計。
//! OS とファイルに触らないので、Web 版 (`crates/rarvs-web`) もこのファイルを使う。

use crate::muse::{MuseIn, MuseOwnedIn};
use rarvs_ced::CedFormat;
use rarvs_core::aspect;
use rarvs_ld::LdFormat;
use rarvs_ntsc::adjust::InputAdjust;
use rarvs_ntsc::params::InputParams;
use rarvs_ntsc::{Params, RgbFrame, RgbaFrame};
use rarvs_signalfile::Quality;
use serde::Serialize;

/// VHS パイプラインの先頭と同じ入力画質調整を HD 経路にも適用する。
pub fn adjust_hd_input(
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
pub fn yiq_to_rgb(src: &rarvs_composite::frame::YiqFrame) -> RgbFrame {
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
pub fn rgb_to_video(src: &RgbFrame, out: &mut rarvs_ntsc::VideoFrame) {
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
pub fn video_to_rgba(src: &rarvs_ntsc::VideoFrame, out: &mut RgbaFrame) {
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

/// 今の経路の出力の表示縦横比 (ピクセルの縦横比ではなく、画面としての縦横比)。
pub fn source_aspect(p: &Params) -> (u32, u32) {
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

pub fn ld_format(tv: &rarvs_ntsc::Standard) -> LdFormat {
    let (active_width, frame_lines) = tv.image_size();
    LdFormat {
        active_width,
        frame_lines,
        field_rate_num: if tv.is_pal() { 50 } else { 60_000 },
        field_rate_den: if tv.is_pal() { 1 } else { 1001 },
        pal: tv.is_pal(),
    }
}

pub fn ced_format(tv: &rarvs_ntsc::Standard) -> CedFormat {
    if tv.is_pal() { CedFormat::pal() } else { CedFormat::ntsc() }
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

/// 停止中の画面の色 (ブルーバックか黒)
pub fn standby_color(p: &Params) -> [u8; 3] {
    if p.deck.blue_back { [16, 24, 192] } else { [0; 3] }
}
