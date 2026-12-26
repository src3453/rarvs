//! CED のディスク・針・伝送路・プレイヤー・欠陥のパラメータ。
//!
//! GUI とは JSON (serde) でやり取りする。すべて `#[serde(default)]` を付ける。

use serde::{Deserialize, Serialize};

/// ディスクに記録する音声搬送波。音声は復調しないが、映像への妨害 (サウンドビート) の元になる。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CedAudioCarriers {
    None,
    /// 716 kHz だけ
    #[default]
    Mono,
    /// 716 kHz と 905 kHz
    Stereo,
}

impl CedAudioCarriers {
    pub fn count(self) -> usize {
        match self {
            Self::None => 0,
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}

/// ディスクの位置と形のずれ。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedDiscParams {
    /// 再生を始める位置 [分]。内周ほど波長が短く、画質が落ちる。
    pub start_minutes: f32,
    /// 芯ずれ (回転軸と溝の中心の距離) [µm]。
    pub eccentricity_um: f32,
    /// 反りの高さ p-p [mm]。
    pub warp_mm: f32,
    /// 表面のうねり (オレンジピール) の rms [µm]。
    pub waviness_um: f32,
}

impl Default for CedDiscParams {
    fn default() -> Self {
        Self { start_minutes: 0.0, eccentricity_um: 60.0, warp_mm: 0.2, waviness_um: 0.05 }
    }
}

/// 針。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedStylusParams {
    /// 針圧 [mg]。
    pub tracking_force_mg: f32,
    /// 電極の摩耗・欠け 0–1。
    pub wear: f32,
}

impl Default for CedStylusParams {
    fn default() -> Self {
        Self { tracking_force_mg: 65.0, wear: 0.0 }
    }
}

/// 溝への記録と表面の雑音。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedChannelParams {
    /// 最内周・5 MHz での搬送波対雑音比 (30 kHz 帯域) [dB]。
    pub cnr_db: f32,
    /// 記録する凹凸の p-p [nm]。
    pub signal_depth_nm: f32,
    pub audio: CedAudioCarriers,
}

impl Default for CedChannelParams {
    fn default() -> Self {
        Self { cnr_db: 44.5, signal_depth_nm: 85.0, audio: CedAudioCarriers::Mono }
    }
}

/// プレイヤーの補正回路。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedPlayerParams {
    /// アームストレッチャー (針を溝方向に動かす時間軸補正)。
    pub arm_stretcher: bool,
    /// 色の位相の PLL (5.11 MHz の VCXO)。
    pub color_pll: bool,
    /// 欠陥を 1 ライン前の信号で置き換える。
    pub defect_correction: bool,
    /// 欠陥とみなす搬送波の低下 [dB]。
    pub defect_threshold_db: f32,
    /// 非線形アパーチャ補正 (サウンドビートの打ち消し)。
    pub nlac: bool,
    /// DAXI で溝の戻りを見つけ、針を 2 溝進める。
    pub groove_correction: bool,
    /// 輝度の高域のコアリング [IRE]。
    pub coring_ire: f32,
}

impl Default for CedPlayerParams {
    fn default() -> Self {
        Self {
            arm_stretcher: true,
            color_pll: true,
            defect_correction: true,
            defect_threshold_db: 14.0,
            nlac: true,
            groove_correction: true,
            coring_ire: 1.0,
        }
    }
}

/// ディスク面の欠陥。位置はディスク座標に固定。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedDefectParams {
    /// ゴミ [個/面]。
    pub dust: u32,
    /// ゴミの平均の直径 [µm] (小さいほど多い指数分布)。
    pub dust_size_um: f32,
    /// 傷 [本/面]。
    pub scratches: u32,
    /// 傷の長さ [mm]。
    pub scratch_length_mm: f32,
    /// 傷の幅 [µm]。
    pub scratch_width_um: f32,
}

impl Default for CedDefectParams {
    fn default() -> Self {
        Self { dust: 1500, dust_size_um: 5.0, scratches: 0, scratch_length_mm: 8.0, scratch_width_um: 6.0 }
    }
}

/// CED の経路全体の設定。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CedParams {
    /// CED の経路を使う。
    pub enabled: bool,
    pub disc: CedDiscParams,
    pub stylus: CedStylusParams,
    pub channel: CedChannelParams,
    pub player: CedPlayerParams,
    pub defects: CedDefectParams,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_json_is_the_default() {
        let p: CedParams = serde_json::from_str("{}").unwrap();
        assert_eq!(p, CedParams::default());
        let p: CedParams = serde_json::from_str(r#"{"enabled":true,"channel":{"audio":"stereo"}}"#).unwrap();
        assert!(p.enabled && p.channel.audio == CedAudioCarriers::Stereo && p.stylus == CedStylusParams::default());
    }
}
