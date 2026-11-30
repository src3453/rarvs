//! クロックと周波数（§3, Table 1）。
//!
//! MUSE の周波数はすべてライン周波数 f_L = 33,750 Hz の整数倍で定義されている。浮動小数の Hz を
//! 累積させないよう、周波数は f_L に対する倍率 [`LineMultiple`] で保持する。
//!
//! 標本位置は 97.2 MHz 格子（= 2880 f_L、1 単位 ≈ 10.3 ns）上の整数で表す。97.2 MHz は
//! 48.6 / 32.4 / 24.3 / 16.2 / 8.1 / 4.05 MHz の公倍数なので、YM・C 系の標本位置はすべてこの格子に乗る。

/// ライン周波数 f_L [Hz]（§3）。
pub const F_LINE_HZ: u32 = 33_750;

/// f_L の整数倍で表した周波数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineMultiple(pub u32);

impl LineMultiple {
    /// 周波数 [Hz]。
    pub const fn hz(self) -> u64 {
        self.0 as u64 * F_LINE_HZ as u64
    }

    /// 1 ラインあたりの標本数（= 倍率そのもの）。
    pub const fn samples_per_line(self) -> u32 {
        self.0
    }

    /// 97.2 MHz 格子での 1 標本の幅 [格子単位]。97.2 MHz を割り切れないときは `None`。
    pub const fn lattice_units_per_sample(self) -> Option<u32> {
        if F_97_2.0.is_multiple_of(self.0) { Some(F_97_2.0 / self.0) } else { None }
    }
}

/// 参照フィルタ（Table 2）の標本化周波数。Fig.3 の標本格子の最小刻み。
pub const F_97_2: LineMultiple = LineMultiple(2880);
/// スタジオ標本化周波数。
pub const F_74_25: LineMultiple = LineMultiple(2200);
/// YM フィールドオフセット前（デコーダ内部の処理周波数）。
pub const F_48_6: LineMultiple = LineMultiple(1440);
/// YM 時間圧縮後。
pub const F_44_55: LineMultiple = LineMultiple(1320);
/// YM 周波数変換後。動きベクトル水平単位、VIT インパルス幅。
pub const F_32_4: LineMultiple = LineMultiple(960);
/// YM フィールドオフセット標本。
pub const F_24_3: LineMultiple = LineMultiple(720);
/// 伝送標本化周波数（1 ライン 480 クロック）。
pub const F_16_2: LineMultiple = LineMultiple(480);
/// C 時間圧縮後。
pub const F_14_85: LineMultiple = LineMultiple(440);
/// 音声データ三値信号ボーレート。静止部ロールオフの 6 dB 点。
pub const F_12_15: LineMultiple = LineMultiple(360);
/// ベースバンド帯域、C 中間。
pub const F_8_1: LineMultiple = LineMultiple(240);
/// C 最終標本化。
pub const F_4_05: LineMultiple = LineMultiple(120);
/// 音声データビットレート。
pub const F_1_35: LineMultiple = LineMultiple(40);

/// 1 ラインの長さ [97.2 MHz 格子単位]。
pub const LATTICE_UNITS_PER_LINE: u32 = F_97_2.0;
/// 伝送クロック（16.2 MHz）1 つの幅 [格子単位]。
pub const LATTICE_UNITS_PER_CLOCK: u32 = F_97_2.0 / F_16_2.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequencies_match_table1() {
        assert_eq!(F_97_2.hz(), 97_200_000);
        assert_eq!(F_74_25.hz(), 74_250_000);
        assert_eq!(F_48_6.hz(), 48_600_000);
        assert_eq!(F_44_55.hz(), 44_550_000);
        assert_eq!(F_32_4.hz(), 32_400_000);
        assert_eq!(F_24_3.hz(), 24_300_000);
        assert_eq!(F_16_2.hz(), 16_200_000);
        assert_eq!(F_14_85.hz(), 14_850_000);
        assert_eq!(F_12_15.hz(), 12_150_000);
        assert_eq!(F_8_1.hz(), 8_100_000);
        assert_eq!(F_4_05.hz(), 4_050_000);
        assert_eq!(F_1_35.hz(), 1_350_000);
    }

    #[test]
    fn lattice_divides_ym_and_c_rates() {
        for (f, units) in [(F_48_6, 2), (F_32_4, 3), (F_24_3, 4), (F_16_2, 6), (F_8_1, 12), (F_4_05, 24)] {
            assert_eq!(f.lattice_units_per_sample(), Some(units));
        }
        // 44.55 / 74.25 MHz 系は有理数比で扱う
        assert_eq!(F_44_55.lattice_units_per_sample(), None);
        assert_eq!(LATTICE_UNITS_PER_CLOCK, 6);
    }
}
