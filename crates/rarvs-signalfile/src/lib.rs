//! 取り込んだ映像信号のファイルを読み、受像機に渡せるフィールド ([`Field`]) に直す。
//!
//! 3 種類の信号を扱う ([`SignalKind`])。
//!
//! - コンポジット: 映像端子の信号をそのまま標本化したもの (RARVS の raw 書き出しも同じ)
//! - RF: ヘッド・ピックアップの出力。FM を復調し、テープなら低域変換された色を副搬送波に戻す
//! - TBC: ld-decode / vhs-decode が書き出す、時間軸を直した 4fsc のファイル
//!
//! コンポジットと RF は [`stream`] が同期信号を探し、ラインごとに 4fsc へ標本化し直す。
//!
//! ld-decode / vhs-decode は GPL なので、コードや表は使っていない。搬送波の周波数や時定数などの規格値と、
//! 公開されているファイル形式の事実だけを使う。

mod detect;
mod dsp;
mod pcm;
mod stream;
mod sync;
mod tbc;

pub use detect::{FileInfo, Guess, guess, inspect};
pub use pcm::{FlacInfo, Pcm, flac_info};
pub use rarvs_composite::field::Field;
pub use stream::{StreamDecoder, nominal_fs};
pub use tbc::{TbcReader, companion_chroma};

use rarvs_core::timing::TvStandard;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Composite,
    Rf,
    Tbc,
}

/// 標本の形式。`Flac` は外のデコーダーで 16 bit に展開して読む
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFormat {
    U8,
    S8,
    U16,
    S16,
    /// 10 bit を隙間なく詰めたもの (Domesday Duplicator の .lds)
    Packed10,
    Flac,
}

impl SampleFormat {
    pub fn bytes(self) -> usize {
        match self {
            Self::U8 | Self::S8 => 1,
            Self::U16 | Self::S16 | Self::Packed10 | Self::Flac => 2,
        }
    }
}

/// コンポジット信号の振幅の決め方
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode")]
pub enum Levels {
    /// 同期の先端とブランキングを測って合わせる
    Auto,
    /// 最小・最大のコードに当たる IRE
    Fixed { lo: f32, hi: f32 },
}

/// FM の RF の復調に使う値
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RfParams {
    /// 同期の先端とホワイトピークの搬送波 [MHz]
    pub sync_mhz: f32,
    pub white_mhz: f32,
    /// 復調した映像の帯域 [MHz]
    pub video_bw_mhz: f32,
    /// ディエンファシスの時定数 [µs]: (1 + s t2) / (1 + s t1)
    pub t1_us: f32,
    pub t2_us: f32,
    /// 低域変換した色の搬送波 [kHz]。0 なら、色もコンポジットのまま FM 記録されている (LaserDisc)
    pub color_under_khz: f32,
}

/// 媒体ごとの RF の既定値
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RfPreset {
    pub id: &'static str,
    pub standard: TvStandard,
    pub rf: RfParams,
}

/// 選べる媒体。ディエンファシスは VHS (IEC 60774-1) と LaserDisc が規格値で、ほかのテープは VHS の値で代用する
pub fn rf_presets() -> Vec<RfPreset> {
    use TvStandard::{Ntsc, Pal};
    let tape = |id, standard, sync_mhz, white_mhz, video_bw_mhz, color_under_khz| RfPreset {
        id,
        standard,
        rf: RfParams { sync_mhz, white_mhz, video_bw_mhz, t1_us: 1.3, t2_us: 0.26, color_under_khz },
    };
    let disc = |standard: TvStandard| {
        let s = rarvs_ld::format::spec(standard == Pal);
        RfPreset {
            id: "ld",
            standard,
            rf: RfParams {
                sync_mhz: s.f_sync_hz * 1e-6,
                white_mhz: s.f_white_hz * 1e-6,
                video_bw_mhz: if standard == Pal { 5.2 } else { 4.6 },
                t1_us: s.pre_t1_s * 1e6,
                t2_us: s.pre_t2_s * 1e6,
                color_under_khz: 0.0,
            },
        }
    };
    vec![
        tape("vhs", Ntsc, 3.4, 4.4, 3.2, 629.371),
        tape("vhs", Pal, 3.8, 4.8, 3.2, 626.953),
        tape("svhs", Ntsc, 5.4, 7.0, 5.0, 629.371),
        tape("svhs", Pal, 5.4, 7.0, 5.0, 626.953),
        tape("beta", Ntsc, 3.6, 4.8, 3.2, 688.374),
        tape("beta", Pal, 3.8, 5.2, 3.2, 685.547),
        tape("video8", Ntsc, 4.2, 5.4, 3.2, 743.444),
        tape("video8", Pal, 4.2, 5.4, 3.2, 732.422),
        tape("hi8", Ntsc, 5.7, 7.7, 5.0, 743.444),
        tape("hi8", Pal, 5.7, 7.7, 5.0, 732.422),
        disc(Ntsc),
        disc(Pal),
    ]
}

/// ウィザードで決めた読み方
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalSpec {
    pub path: PathBuf,
    pub kind: SignalKind,
    pub standard: TvStandard,
    pub sample: SampleFormat,
    /// 標本化周波数 [Hz] (TBC では使わない)
    pub sample_rate: f64,
    pub channels: u16,
    pub channel: u16,
    pub invert: bool,
    pub levels: Levels,
    pub rf: RfParams,
    /// TBC の色のファイル (vhs-decode の `_chroma.tbc`)
    pub chroma: Option<PathBuf>,
    /// 読んだ信号を、さらにテープの劣化に通す
    #[serde(default)]
    pub through_tape: bool,
}

/// 読めた信号の状態
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Quality {
    /// 水平同期を見つけられたラインの割合
    pub lines: f32,
    /// 垂直同期を見つけた
    pub vsync: bool,
    /// 測ったライン周期から逆算した標本化周波数 [Hz] (0 = 分からない)
    pub measured_rate: f64,
    /// 色のバーストのそろい具合 (0..1)
    pub burst: f32,
}

/// 復号した 1 フィールド。`field.parity` は信号から決めた偶奇
#[derive(Clone, Debug)]
pub struct Decoded {
    pub field: Field,
    /// ファイルの先頭からの時刻 [秒]
    pub time: f64,
    pub quality: Quality,
}

/// 種類によらず、フィールドを順に読む
pub enum Reader {
    Stream(Box<StreamDecoder>),
    Tbc(Box<TbcReader>),
}

impl Reader {
    /// `seconds` の位置から読み始める。`pcm` は標本の取り出し方 (TBC なら使わない)
    pub fn open(spec: &SignalSpec, pcm: impl FnOnce() -> Result<Pcm, String>, seconds: f64) -> Result<Self, String> {
        Ok(match spec.kind {
            SignalKind::Tbc => Self::Tbc(Box::new(TbcReader::open(spec, seconds)?)),
            _ => Self::Stream(Box::new(StreamDecoder::open(spec, pcm()?, seconds)?)),
        })
    }

    pub fn next_field(&mut self) -> Result<Option<Decoded>, String> {
        match self {
            Self::Stream(s) => s.next_field(),
            Self::Tbc(t) => t.next_field(),
        }
    }

    /// 全体の長さ [秒]
    pub fn duration(&self) -> Option<f64> {
        match self {
            Self::Stream(s) => s.duration(),
            Self::Tbc(t) => Some(t.duration()),
        }
    }
}
