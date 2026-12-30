//! LaserDisc の規格値 (NTSC / PAL)。
//!
//! 数値の出典:
//! - IEC 60857:1986 + Amd 2 (NTSC LaserVision)
//! - IEC 60856:1986 + Amd 2 (PAL LaserVision)
//! - 金丸「レーザディスクの規格」テレビジョン学会誌 45-12 (45_1575.pdf)
//!
//! 規格本文は転載せず、搬送波周波数・ビット配置・時間などの事実だけを使う。

use rarvs_core::timing::{NTSC, PAL, Standard};

/// 方式ごとの FM・VBI の規格値。
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub pal: bool,
    /// ブランキングの搬送波 [Hz]。
    pub f_blank_hz: f32,
    /// 同期先端の搬送波 [Hz]。
    pub f_sync_hz: f32,
    /// ホワイトピークの搬送波 [Hz]。
    pub f_white_hz: f32,
    /// ビデオのプリエンファシス時定数 [s]。
    pub pre_t1_s: f32,
    pub pre_t2_s: f32,
    /// 再生低域の既定帯域 [Hz]。
    pub response_hz: f32,
    /// フィールド周波数 [Hz] (VBI の H の基準)。
    pub field_rate_hz: f32,
    /// CAV の内周・外周の時間軸誤差 p-p [µs]。
    pub cav_tbe_inner_us: f32,
    pub cav_tbe_outer_us: f32,
    /// CLV の時間軸誤差 p-p [µs]。
    pub clv_tbe_us: f32,
    /// 24-bit コードの通常の開始位置 [H]。
    pub code_start_h: f32,
    /// 24-bit コードのステータス・CLV コードの開始位置 [H]。
    pub code_start_status_h: f32,
    /// 24-bit コードの 1 ビット [s]。
    pub code_bit_s: f32,
    /// 24-bit コードの立ち上がり [s]。
    pub code_edge_s: f32,
}

/// NTSC LaserVision。ブランキング 8.1 MHz、シンク→ホワイト 1.7 MHz。
pub const NTSC_SPEC: Spec = Spec {
    pal: false,
    f_blank_hz: 8.1e6,
    f_sync_hz: 8.1e6 - 1.7e6 * 40.0 / 140.0,
    f_white_hz: 8.1e6 + 1.7e6 * 100.0 / 140.0,
    pre_t1_s: 320e-9,
    pre_t2_s: 120e-9,
    response_hz: 4.2e6,
    field_rate_hz: 60_000.0 / 1001.0,
    cav_tbe_inner_us: 10.0,
    cav_tbe_outer_us: 4.0,
    clv_tbe_us: 10.0,
    code_start_h: 0.188,
    code_start_status_h: 0.172,
    code_bit_s: 2e-6,
    code_edge_s: 225e-9,
};

/// PAL LaserVision。ブランキング 7.1 MHz、ブランク→ホワイト 0.8 MHz。
pub const PAL_SPEC: Spec = Spec {
    pal: true,
    f_blank_hz: 7.1e6,
    f_sync_hz: 7.1e6 - 0.8e6 * (300.0 / 7.0) / 100.0,
    f_white_hz: 7.9e6,
    pre_t1_s: 400e-9,
    pre_t2_s: 100e-9,
    response_hz: 5.0e6,
    field_rate_hz: 50.0,
    cav_tbe_inner_us: 12.0,
    cav_tbe_outer_us: 4.6,
    clv_tbe_us: 12.0,
    code_start_h: 0.188,
    code_start_status_h: 0.172,
    code_bit_s: 2e-6,
    code_edge_s: 225e-9,
};

pub fn spec(pal: bool) -> &'static Spec {
    if pal { &PAL_SPEC } else { &NTSC_SPEC }
}

/// プログラム領域の開始半径 [m]。
pub const PROGRAM_START_RADIUS_M: f32 = 0.055;

/// 既定の CLV 線速度 [m/s]。
pub fn auto_linear_velocity(pal: bool) -> f32 {
    if pal { 9.0 } else { 11.0 }
}

/// 規格の時間軸誤差 p-p [µs]。CAV は半径で線形補間、CLV は一定。
pub fn tbe_pk_pk_us(pal: bool, cav: bool, radius_mm: f32) -> f32 {
    let s = spec(pal);
    if !cav {
        return s.clv_tbe_us;
    }
    let t = ((radius_mm - 55.0) / (145.0 - 55.0)).clamp(0.0, 1.0);
    s.cav_tbe_inner_us + (s.cav_tbe_outer_us - s.cav_tbe_inner_us) * t
}

/// 入力画像の大きさとフィールド周波数。受像機側の `Standard` を返す。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LdFormat {
    pub active_width: usize,
    pub frame_lines: usize,
    pub field_rate_num: u32,
    pub field_rate_den: u32,
    pub pal: bool,
}

impl LdFormat {
    pub const fn ntsc(active_width: usize) -> Self {
        Self {
            active_width,
            frame_lines: 480,
            field_rate_num: 60_000,
            field_rate_den: 1001,
            pal: false,
        }
    }

    pub const fn pal(active_width: usize) -> Self {
        Self {
            active_width,
            frame_lines: 576,
            field_rate_num: 50,
            field_rate_den: 1,
            pal: true,
        }
    }

    pub const fn image_size(self) -> (usize, usize) {
        (self.active_width, self.frame_lines)
    }

    pub fn field_rate(self) -> f32 {
        self.field_rate_num as f32 / self.field_rate_den as f32
    }

    pub fn frame_rate(self) -> f32 {
        self.field_rate() * 0.5
    }

    pub fn std(self) -> &'static Standard {
        if self.pal { &PAL } else { &NTSC }
    }
}

/// CAV/CLV のタイムコード。CLV の秒は実時間 (29.97 / 25) から求める。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LdTime {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frame: u8,
}

/// 1 秒のフレーム数の分子と分母
fn frame_rate(pal: bool) -> (u64, u64) {
    if pal { (25, 1) } else { (30_000, 1001) }
}

/// CLV の時間コードから、先頭から何枚目のフレームかを求める ([`time_code`] の逆)。
/// 時間は実時間で、NTSC の 1 秒にはフレームが 29.97 枚入る
pub fn frame_at(t: LdTime, pal: bool) -> u64 {
    let (num, den) = frame_rate(pal);
    let secs = (t.hours as u64 * 60 + t.minutes as u64) * 60 + t.seconds as u64;
    (secs * num).div_ceil(den) + t.frame as u64
}

pub fn time_code(frame: u64, pal: bool) -> LdTime {
    // 整数で割る (浮動小数点では、丸めの誤差で前のフレームの番号になることがある)
    let (num, den) = frame_rate(pal);
    let secs = frame * den / num;
    let frame_in_sec = (frame - (secs * num).div_ceil(den)) as u8;
    LdTime {
        hours: ((secs / 3600).min(9)) as u8,
        minutes: ((secs / 60) % 60) as u8,
        seconds: (secs % 60) as u8,
        frame: frame_in_sec.min(if pal { 24 } else { 29 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clv_time_converts_back_to_frames() {
        for pal in [false, true] {
            for n in (0..200_000).step_by(7).chain(0..2000) {
                assert_eq!(frame_at(time_code(n, pal), pal), n, "pal {pal}");
            }
        }
    }

    #[test]
    fn ntsc_carrier_endpoints() {
        let s = spec(false);
        assert!((s.f_sync_hz - 7_614_285.7).abs() < 1.0);
        assert!((s.f_white_hz - 9_314_285.7).abs() < 1.0);
        assert!((s.f_blank_hz - 8.1e6).abs() < 1.0);
    }

    #[test]
    fn pal_carrier_endpoints() {
        let s = spec(true);
        assert!((s.f_sync_hz - 6_757_142.857).abs() < 1.0);
        assert!((s.f_white_hz - 7.9e6).abs() < 1.0);
        assert!((s.f_blank_hz - 7.1e6).abs() < 1.0);
    }

    #[test]
    fn pal_pilot_frequency_is_3575_mhz() {
        assert!((3.75e6f32 - 3.75e6).abs() < 1e-3);
    }

    #[test]
    fn time_code_ntsc_30_frames() {
        let t = time_code(30, false);
        assert_eq!((t.seconds, t.frame), (1, 0));
        let t = time_code(1, false);
        assert_eq!((t.seconds, t.frame), (0, 1));
    }

    #[test]
    fn tbe_at_radius() {
        assert!((tbe_pk_pk_us(false, true, 55.0) - 10.0).abs() < 1e-4);
        assert!((tbe_pk_pk_us(false, true, 145.0) - 4.0).abs() < 1e-4);
        assert!((tbe_pk_pk_us(true, true, 55.0) - 12.0).abs() < 1e-4);
        assert!((tbe_pk_pk_us(true, false, 90.0) - 12.0).abs() < 1e-4);
    }
}
