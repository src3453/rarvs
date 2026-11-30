//! LaserDisc のディスク・伝送路・欠陥のパラメータ。
//!
//! GUI とは JSON (serde) でやり取りする。すべて `#[serde(default)]` を付け、
//! 古いプリセットも読めるようにしている。

use serde::{Deserialize, Serialize};

/// ディスクの記録方式。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LdDiscType {
    /// 標準再生 (CAV): 1 フレーム = 1 回転。
    #[default]
    Cav,
    /// 長時間再生 (CLV): 線速度一定。
    Clv,
}

/// ディスクの直径。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum LdDiscSize {
    /// 12 インチ (番組領域の最大半径 145 mm)。
    #[default]
    #[serde(rename = "12_inch")]
    Inch12,
    /// 8 インチ (最大半径 96 mm)。
    #[serde(rename = "8_inch")]
    Inch8,
}

impl LdDiscSize {
    pub fn max_radius_m(self) -> f32 {
        match self {
            Self::Inch12 => 0.145,
            Self::Inch8 => 0.096,
        }
    }
}

/// ディスクの面 (ステータスコードの X32 にだけ使う)。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum LdSide {
    #[default]
    #[serde(rename = "side_1")]
    Side1,
    #[serde(rename = "side_2")]
    Side2,
}

/// 音声モード。音声そのものは作らず、ステータスコードの X4 にだけ反映する。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LdAudioMode {
    #[default]
    Stereo,
    Mono,
    Bilingual,
    Ch1MonoDump,
}

impl LdAudioMode {
    /// ステータスコード X4 の値。
    pub fn x4(self) -> u8 {
        match self {
            Self::Stereo => 0x0,
            Self::Mono => 0x1,
            Self::Bilingual => 0x3,
            Self::Ch1MonoDump => 0x8,
        }
    }
}

/// ディスクの物理・アドレス設定。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LdDiscParams {
    pub disc_type: LdDiscType,
    pub size: LdDiscSize,
    pub side: LdSide,
    /// トラックピッチ [µm]。規格は 1.6 µm。
    pub track_pitch_um: f32,
    /// CLV の線速度 [m/s]。0 で自動 (NTSC 11.0 / PAL 9.0)。
    pub linear_velocity_mps: f32,
    /// CAV の最初のピクチャ番号。0 は 1 に丸める。
    pub start_picture: u32,
    /// チャプタ番号 (0–79)。
    pub chapter: u8,
    /// CX 方式 (ステータスコードの DC/BA)。
    pub cx: bool,
    pub audio_mode: LdAudioMode,
    /// 文字放送 (ステータスコード X33)。
    pub teletext: bool,
    /// コピー許可 (ステータスコード X34。false = コピー禁止)。
    pub copy_permitted: bool,
}

impl Default for LdDiscParams {
    fn default() -> Self {
        Self {
            disc_type: LdDiscType::Cav,
            size: LdDiscSize::Inch12,
            side: LdSide::Side1,
            track_pitch_um: 1.6,
            linear_velocity_mps: 0.0,
            start_picture: 1,
            chapter: 1,
            cx: true,
            audio_mode: LdAudioMode::Stereo,
            teletext: false,
            copy_permitted: false,
        }
    }
}

/// ビデオ FM 伝送路とプレイヤーの信号処理。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LdChannelParams {
    /// RF 搬送波対雑音比 [dB]。
    pub cnr_db: f32,
    /// 再生低域の帯域 [MHz]。0 で自動 (NTSC 4.2 / PAL 5.0)。
    pub response_mhz: f32,
    /// 規格の時間軸誤差に対する倍率。
    pub tbe_scale: f32,
    /// プレイヤーの TBC。
    pub tbc: bool,
    /// TBC の補正範囲 (片側) [µs]。
    pub tbc_window_us: f32,
    /// ドロップアウト補償。
    pub doc: bool,
    /// DOC が検出する RF 低下 [dB]。
    pub doc_threshold_db: f32,
}

impl Default for LdChannelParams {
    fn default() -> Self {
        Self {
            cnr_db: 42.0,
            response_mhz: 0.0,
            tbe_scale: 1.0,
            tbc: true,
            tbc_window_us: 12.0,
            doc: true,
            doc_threshold_db: 8.0,
        }
    }
}

/// ディスクの目に見える欠陥。すべてディスク座標上の固定パターン。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LdDefectParams {
    /// プレス起因の微小ピンホール [個/面]。
    pub pinholes: u32,
    /// ゴミ [個/面]。
    pub dust: u32,
    /// ゴミ直径の中央値 [µm]。対数正規 (σ = 0.5)。
    pub dust_size_um: f32,
    /// 傷 [本/面]。
    pub scratches: u32,
    /// 傷の長さ [mm]。
    pub scratch_length_mm: f32,
    /// 傷の幅 [µm]。
    pub scratch_width_um: f32,
    /// 傷の向き。0 = 円周方向、1 = 半径方向。各傷で確率として使う。
    pub scratch_radial: f32,
    /// Disc Rot の領域 [箇所/面]。
    pub rot_areas: u32,
    /// Rot 領域の半径 [mm]。
    pub rot_size_mm: f32,
    /// Rot の進行度 0–1。ピンホール密度と反射率低下に効く。
    pub rot_severity: f32,
}

impl Default for LdDefectParams {
    fn default() -> Self {
        Self {
            pinholes: 100,
            dust: 40,
            dust_size_um: 120.0,
            scratches: 0,
            scratch_length_mm: 12.0,
            scratch_width_um: 30.0,
            scratch_radial: 0.5,
            rot_areas: 0,
            rot_size_mm: 8.0,
            rot_severity: 0.5,
        }
    }
}

/// LaserDisc の経路全体の設定。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LdParams {
    /// LaserDisc の経路を使う。
    pub enabled: bool,
    pub disc: LdDiscParams,
    pub channel: LdChannelParams,
    pub defects: LdDefectParams,
}
