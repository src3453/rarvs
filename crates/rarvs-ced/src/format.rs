//! CED の規格値 (525/60・625/50)。
//!
//! 出典:
//! - \[C78\] J. K. Clemens, RCA Review 39-1 (1978) pp. 33–59
//! - \[B81\] J. J. Brandinger, RCA Review 42-3 (1981) pp. 333–366、とくに Appendix 1
//! - \[R81\] M. D. Ross et al., RCA Review 42-3 (1981) pp. 394–407

use rarvs_core::timing::{NTSC, PAL, Standard};

/// 1 回転に記録するフィールド数 (450 rpm × 60 Hz、375 rpm × 50 Hz のどちらも 8)。
pub const FIELDS_PER_REV: u64 = 8;
/// 溝のピッチ [m] (9541 本/インチ)。
pub const GROOVE_PITCH_M: f64 = 0.0254 / 9541.0;
/// 番組の開始半径 [m] (直径 29.1 cm)。
pub const START_RADIUS_M: f64 = 0.1455;
/// 性能の基準にする最内周 [m] (2.9 インチ)。
pub const INNER_RADIUS_M: f64 = 0.07366;
/// 針が届く最小半径 [m] (Post Program の内径 13.56 cm)。
pub const END_RADIUS_M: f64 = 0.0678;

/// 映像 FM: ブランキングの周波数 [Hz] と 1 IRE あたりの偏移 [Hz] (シンク 4.3 MHz、白 6.3 MHz)。
pub const FM_BLANK_HZ: f64 = 4.3e6 + 40.0 * FM_HZ_PER_IRE;
pub const FM_HZ_PER_IRE: f64 = 2.0e6 / 140.0;
/// 輝度だけのクリップと、色を足した後のクリップ [IRE]。
pub const LUMA_CLIP: (f32, f32) = (-66.0, 140.0);
pub const TOTAL_CLIP: (f32, f32) = (-70.0, 144.0);
/// RC プリエンファシスの時定数 [s]。
pub const PRE_T1_S: f32 = 640e-9;
pub const PRE_T2_S: f32 = 160e-9;
/// 直線位相プリエンファシスの上限 [dB]。量は周波数 [MHz] の 2 乗。
pub const LINEAR_PRE_MAX_DB: f64 = 12.0;
/// 記録する色信号の倍率 (NTSC 比)。
pub const CHROMA_BOOST: f32 = 2.7;
/// 音声搬送波の映像搬送波に対する振幅 (-20 dB)。
pub const AUDIO_LEVEL: f64 = 0.1;

/// 欠陥検出器が正常とみなす搬送波の周期の半分 [s]。
pub const HALF_PERIOD_S: (f64, f64) = (60e-9, 200e-9);
/// 置換信号に足す遅れ (1.534 MHz の半周期 = 325 ns) [副搬送波の周期]。
pub const SUBSTITUTE_DELAY_CYCLES: f64 = 0.5;

/// 埋め込み副搬送波の 1 ラインあたりの周期数。525/60 は 195/2、625/50 は 195/2 - 25 Hz ぶん。
pub fn buried_cycles_per_line(s: &Standard) -> f64 {
    if s.is_pal() { 97.5 - 25.0 / 15_625.0 } else { 97.5 }
}

/// 音声搬送波の 1 ラインあたりの周期数 (91 fH/2 と 115 fH/2)。
pub const AUDIO_CYCLES_PER_LINE: [f64; 2] = [45.5, 57.5];

/// 1 回転のライン数 (4 フレーム)。
pub fn lines_per_rev(s: &Standard) -> f64 {
    (FIELDS_PER_REV / 2) as f64 * s.frame_total_lines as f64
}

/// 1 ラインの時間 [s]。
pub fn line_time(s: &Standard) -> f64 {
    s.line_samples as f64 / s.fs as f64
}

/// 1 回転の時間 [s]。525/60 は電源同期の 60 Hz ではなく 59.94 Hz で回すものとする。
pub fn rev_time(s: &Standard) -> f64 {
    lines_per_rev(s) * line_time(s)
}

/// 番組の先頭から `rev` 回転したところの半径 [m]。
pub fn radius_at(rev: f64) -> f64 {
    (START_RADIUS_M - rev * GROOVE_PITCH_M).clamp(END_RADIUS_M, START_RADIUS_M)
}

/// 半径 `r` での針と溝の相対速度 [m/s]。
pub fn groove_velocity(s: &Standard, r: f64) -> f64 {
    std::f64::consts::TAU * r / rev_time(s)
}

/// 番組の先頭から `minutes` 分のところのフィールド番号。セクタ (1/8 回転) の位相を保つため 8 の倍数にする。
pub fn field_at_minutes(s: &Standard, minutes: f32) -> u64 {
    let fields = minutes.max(0.0) as f64 * 60.0 * s.field_rate as f64;
    (fields / FIELDS_PER_REV as f64).round() as u64 * FIELDS_PER_REV
}

/// 入力画像の大きさとテレビ方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CedFormat {
    pub pal: bool,
}

impl CedFormat {
    pub const fn ntsc() -> Self {
        Self { pal: false }
    }

    pub const fn pal() -> Self {
        Self { pal: true }
    }

    pub fn std(self) -> &'static Standard {
        if self.pal { &PAL } else { &NTSC }
    }

    pub fn image_size(self) -> (usize, usize) {
        self.std().image_size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carriers_follow_the_published_table() {
        let f = |ire: f64| FM_BLANK_HZ + FM_HZ_PER_IRE * ire;
        for (ire, want) in [(-40.0, 4.3e6), (0.0, 4.871e6), (100.0, 6.3e6), (144.0, 6.929e6), (-66.0, 3.929e6)] {
            assert!((f(ire) - want).abs() < 1e3, "{ire}: {}", f(ire));
        }
        let fh = |s: &Standard| 1.0 / line_time(s);
        assert!((buried_cycles_per_line(&NTSC) * fh(&NTSC) - 1.534e6).abs() < 1e3);
        assert!((buried_cycles_per_line(&PAL) * fh(&PAL) - 1.523e6).abs() < 1e3);
        assert!((AUDIO_CYCLES_PER_LINE[0] * fh(&NTSC) - 715.9e3).abs() < 100.0);
        assert!((AUDIO_CYCLES_PER_LINE[1] * fh(&NTSC) - 904.7e3).abs() < 100.0);
    }

    #[test]
    fn disc_geometry_follows_the_published_table() {
        assert!((60.0 / rev_time(&NTSC) - 449.55).abs() < 0.01);
        assert!((60.0 / rev_time(&PAL) - 375.0).abs() < 0.05);
        // 60 分で 2.9 インチ (最内周) に達し、6.9 MHz の波長は 0.50 µm になる
        let rev = field_at_minutes(&NTSC, 60.0) as f64 / 8.0;
        let r = radius_at(rev);
        assert!((r - INNER_RADIUS_M).abs() < 2e-4, "{r}");
        assert!((groove_velocity(&NTSC, r) / 6.929e6 - 0.5e-6).abs() < 0.01e-6);
    }
}
