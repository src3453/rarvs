//! 伝送フレーム構造（§3.1 Fig.1, §3.2.2, §3.2.10）と信号レベル（§3, §3.2.7）。
//!
//! ライン番号・クロック番号は規格どおり **1 始まり** で表す（ライン 1–1125、クロック 1–480）。
//! 配列の添字に使うときは `- 1` する。

use std::ops::RangeInclusive;

/// 1 フレームのライン数。
pub const LINES_PER_FRAME: u16 = 1125;
/// 1 ラインの伝送クロック数（16.2 MHz）。
pub const CLOCKS_PER_LINE: u16 = 480;
/// 1 フレームの伝送標本数。
pub const SAMPLES_PER_FRAME: u32 = LINES_PER_FRAME as u32 * CLOCKS_PER_LINE as u32;

/// ヘッダ（HD、水平同期）区間（§3.2.2.1）。
pub const HD_CLOCKS: RangeInclusive<u16> = 1..=11;
/// C 信号区間（94 クロック）。
pub const C_CLOCKS: RangeInclusive<u16> = 12..=105;
/// ガード（レベル 128）。
pub const GUARD_CLOCK: u16 = 106;
/// YM 信号区間（374 クロック）。
pub const YM_CLOCKS: RangeInclusive<u16> = 107..=480;
/// 1 ラインの C 伝送標本数。
pub const C_SAMPLES_PER_LINE: usize = 94;
/// 1 ラインの YM 伝送標本数。
pub const YM_SAMPLES_PER_LINE: usize = 374;

/// HD の水平同期の時刻基準（レベル 128 を横切るクロック、§3.2.9 Fig.10）。
pub const HSYNC_REFERENCE_CLOCK: u16 = 6;

/// 1 フィールドあたりの映像ライン数（C・YM とも）。
pub const ACTIVE_LINES_PER_FIELD: u16 = 516;
/// C は YM より 4 ライン先行する（§3.2.2.2）。
pub const C_LEAD_LINES: u16 = 4;

/// スタジオ 74.25 MHz の有効サンプル数（§3.2.3 Fig.2）。
pub const STUDIO_ACTIVE_SAMPLES: u16 = 1920;
/// 時間圧縮の対象となる中央部（左右 25 サンプルずつ除外）。
pub const STUDIO_MUSE_SAMPLES: u16 = 1870;
/// 左右それぞれで除外するスタジオサンプル数。
pub const STUDIO_MARGIN_SAMPLES: u16 = 25;
/// 44.55 MHz に時間圧縮した後の有効サンプル数。
pub const COMPRESSED_ACTIVE_SAMPLES: u16 = 1122;

/// デコーダ出力（48.6 MHz 相当）の画像サイズ。12/11 時間軸伸長とスタジオ解像度への変換は別段で行う。
pub const DECODED_WIDTH: usize = 1122;
/// デコーダ出力の高さ（516 ライン × 2 フィールド）。
pub const DECODED_HEIGHT: usize = 2 * ACTIVE_LINES_PER_FIELD as usize;

/// フィールド。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// 第 1 フィールド（ライン 1–563）。
    First,
    /// 第 2 フィールド（ライン 564–1125）。
    Second,
}

impl Field {
    /// ライン番号が属するフィールド。
    pub fn of_line(line: u16) -> Field {
        debug_assert!((1..=LINES_PER_FRAME).contains(&line));
        if line <= 563 { Field::First } else { Field::Second }
    }

    /// 映像 C 区間の先頭ライン。
    pub const fn first_c_line(self) -> u16 {
        match self {
            Field::First => 43,
            Field::Second => 605,
        }
    }

    /// 映像 YM 区間の先頭ライン。
    pub const fn first_ym_line(self) -> u16 {
        self.first_c_line() + C_LEAD_LINES
    }

    /// 映像 C 信号のライン範囲（各 516 ライン）。
    pub const fn c_lines(self) -> RangeInclusive<u16> {
        self.first_c_line()..=self.first_c_line() + ACTIVE_LINES_PER_FIELD - 1
    }

    /// 映像 YM 信号のライン範囲（各 516 ライン）。
    pub const fn ym_lines(self) -> RangeInclusive<u16> {
        self.first_ym_line()..=self.first_ym_line() + ACTIVE_LINES_PER_FIELD - 1
    }

    /// 音声・データのライン範囲（YM 区間側、40+4 ライン）。
    pub const fn audio_lines(self) -> RangeInclusive<u16> {
        match self {
            Field::First => 3..=46,
            Field::Second => 565..=608,
        }
    }

    /// 伝送制御信号のライン範囲（5 ライン、C 区間側）。
    pub const fn control_lines(self) -> RangeInclusive<u16> {
        match self {
            Field::First => 559..=563,
            Field::Second => 1121..=1125,
        }
    }

    /// クランプレベル（YM 区間 = 128）のライン。
    pub const fn clamp_line(self) -> u16 {
        match self {
            Field::First => 563,
            Field::Second => 1125,
        }
    }

    /// 映像 C の `row` 番目（0 始まり）のライン番号。
    pub fn c_line(self, row: u16) -> u16 {
        debug_assert!(row < ACTIVE_LINES_PER_FIELD);
        self.first_c_line() + row
    }

    /// 映像 YM の `row` 番目（0 始まり）のライン番号。
    pub fn ym_line(self, row: u16) -> u16 {
        debug_assert!(row < ACTIVE_LINES_PER_FIELD);
        self.first_ym_line() + row
    }
}

/// フレームパルスと VITS を持つライン（§3.2.10, Fig.9）。
pub const FRAME_PULSE_LINES: RangeInclusive<u16> = 1..=2;
/// 番組伝送用制御信号のライン（放送事業者用。LD ではディスクコード）。
pub const PROGRAM_CONTROL_LINE: u16 = 564;
/// VITS 区間のクロック範囲。
pub const VITS_CLOCKS: RangeInclusive<u16> = 216..=316;
/// VITS インパルスのクロック（32.4 MHz で 1 クロック幅）。ライン 1 負極性、ライン 2 正極性。
pub const VITS_IMPULSE_CLOCK: u16 = 264;
/// フレームパルスの開始クロック（ライン 1・2）。
pub const FRAME_PULSE_START_CLOCK: u16 = 317;

/// 線順次の色差信号の種類（§3.2.2.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chroma {
    /// R−YM（奇数ライン）。
    RMinusY,
    /// B−YM（偶数ライン）。
    BMinusY,
}

impl Chroma {
    /// 伝送ライン番号が運ぶ色差信号。
    pub const fn of_line(line: u16) -> Chroma {
        if line % 2 == 1 { Chroma::RMinusY } else { Chroma::BMinusY }
    }
}

/// 信号レベル（8 ビット符号値、§3, §3.2.7）。処理内部では f32 で持つ。
pub mod level {
    /// YM 黒。
    pub const YM_BLACK: f32 = 16.0;
    /// YM グレー。C 無彩色、ガード、クランプレベル、FM 中心周波数も同じ値。
    pub const GRAY: f32 = 128.0;
    /// YM 白クリップ。
    pub const YM_WHITE: f32 = 239.0;
    /// 信号の下限クリップ（C、フレームパルス・制御信号の論理 0）。
    pub const LOW: f32 = 16.0;
    /// 信号の上限クリップ（C、フレームパルス・制御信号の論理 1）。
    pub const HIGH: f32 = 239.0;
    /// HD ヘッダの低レベル（Fig.10）。
    pub const HD_LOW: f32 = 64.0;
    /// HD ヘッダの高レベル（Fig.10）。
    pub const HD_HIGH: f32 = 192.0;
    /// エンコーダが C 振幅に加える利得 [dB]（§3.2.7）。
    pub const C_GAIN_DB: f32 = 3.0;

    /// 正規化 YM（黒 0、白 1）を符号値にする。
    pub fn ym_to_code(v: f32) -> f32 {
        YM_BLACK + (YM_WHITE - YM_BLACK) * v
    }

    /// 符号値を正規化 YM に戻す。
    pub fn code_to_ym(code: f32) -> f32 {
        (code - YM_BLACK) / (YM_WHITE - YM_BLACK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_segments_cover_480_clocks() {
        assert_eq!(HD_CLOCKS.count() + C_CLOCKS.count() + 1 + YM_CLOCKS.count(), CLOCKS_PER_LINE as usize);
        assert_eq!(C_CLOCKS.count(), C_SAMPLES_PER_LINE);
        assert_eq!(YM_CLOCKS.count(), YM_SAMPLES_PER_LINE);
        assert_eq!(*C_CLOCKS.end() + 1, GUARD_CLOCK);
        assert_eq!(GUARD_CLOCK + 1, *YM_CLOCKS.start());
    }

    #[test]
    fn line_assignment_matches_fig1() {
        assert_eq!(Field::First.c_lines(), 43..=558);
        assert_eq!(Field::First.ym_lines(), 47..=562);
        assert_eq!(Field::Second.c_lines(), 605..=1120);
        assert_eq!(Field::Second.ym_lines(), 609..=1124);
        // 制御信号は C 映像区間の直後、YM 映像区間の終端と重なる
        assert_eq!(*Field::First.control_lines().start(), Field::First.c_lines().end() + 1);
        assert_eq!(*Field::Second.control_lines().start(), Field::Second.c_lines().end() + 1);
        assert_eq!(Field::of_line(563), Field::First);
        assert_eq!(Field::of_line(564), Field::Second);
        assert_eq!(Field::of_line(1125), Field::Second);
        // 音声 44 ラインの最後 4 本は C 映像区間と重なる（YM 区間側を使う）
        assert_eq!(Field::First.audio_lines().count(), 44);
        assert_eq!(*Field::First.audio_lines().end() + 1, Field::First.first_ym_line());
    }

    #[test]
    fn chroma_is_line_sequential() {
        assert_eq!(Chroma::of_line(43), Chroma::RMinusY);
        assert_eq!(Chroma::of_line(44), Chroma::BMinusY);
        assert_eq!(Chroma::of_line(605), Chroma::RMinusY);
    }

    #[test]
    fn studio_compression_ratio() {
        assert_eq!(STUDIO_MUSE_SAMPLES + 2 * STUDIO_MARGIN_SAMPLES, STUDIO_ACTIVE_SAMPLES);
        // 74.25 → 44.55 MHz は 5:3。1870 × 3/5 = 1122
        assert_eq!(STUDIO_MUSE_SAMPLES as u32 * 3 / 5, COMPRESSED_ACTIVE_SAMPLES as u32);
        // 44.55 → 48.6 MHz の時間圧縮では標本数は変わらず、YM 374 クロック × (48.6/16.2) = 1122 に一致する
        assert_eq!(YM_SAMPLES_PER_LINE * 3, COMPRESSED_ACTIVE_SAMPLES as usize);
        assert_eq!(DECODED_WIDTH, COMPRESSED_ACTIVE_SAMPLES as usize);
    }
}
