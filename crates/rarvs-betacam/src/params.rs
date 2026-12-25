use serde::{Deserialize, Serialize};

/// ベータカムの C トラックと再生機の設定。Y トラックの搬送波・帯域・雑音・欠陥は、ほかのアナログ
/// フォーマットと同じテープの設定 (`TapeParams`) を使う
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BetacamParams {
    /// C トラックの FM の下端・上端 [MHz]。色差の負・正の最大振幅に割り当てる
    pub c_fm_low_mhz: f32,
    pub c_fm_high_mhz: f32,
    /// ヘッドごとに独立な時間軸の揺れ (rms) [ns]
    pub head_jitter_ns: f32,
    /// C トラックの Y トラックに対する遅れ [ns] (ヘッドの取り付け位置の差)
    pub track_skew_ns: f32,
    /// CTDM の R-Y と B-Y の区間の利得の差 [%]
    pub gain_mismatch_pct: f32,
    /// 再生機の内蔵 TBC (Y・C トラックそれぞれの水平同期で時間軸を直す)
    pub tbc: bool,
    /// TBC の補正範囲 [µs]
    pub tbc_range_us: f32,
    /// 伸張する前の C トラック (CTDM 信号) をそのまま白黒で表示する
    pub show_ctdm: bool,
}

impl Default for BetacamParams {
    /// ベータカム SP の値
    fn default() -> Self {
        Self {
            c_fm_low_mhz: 5.6,
            c_fm_high_mhz: 7.3,
            head_jitter_ns: 5.0,
            track_skew_ns: 40.0,
            gain_mismatch_pct: 0.0,
            tbc: true,
            tbc_range_us: 2.0,
            show_ctdm: false,
        }
    }
}
