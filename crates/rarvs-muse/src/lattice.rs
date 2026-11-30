//! 標本格子（§3.2.4〜3.2.6, Fig.3）と、b1・b9・b10 の位相系列。
//!
//! 位置は 97.2 MHz 格子の整数（[`crate::clock::LATTICE_UNITS_PER_CLOCK`] = 6 単位が伝送 1 クロック）で表す。
//! C は時間圧縮されているので、ここでの位置は伝送波形上の時刻ではなく **画面上の水平位置** である。
//! C と YM の原点は Fig.3 の縦線に合わせて同じとみなしている（TODO(spec): 要確認）。
//!
//! # 「右／左」の極性
//!
//! 規格の文言（b9「奇数ラインの標本点が右なら 1」、b10「標本点が右、かつライン番号÷2 の商が奇数なら 1」）
//! から読んだ極性と、実信号（ハイビジョン LD）を復号できている musecpp の規約は **逆** になる。
//! 格子全体を 1 標本ずらせば区別できないので、規格は原点を明示していないと考えられる。
//! 実信号と互換を保つため、既定値は [`Convention::Musecpp`] とする。

use crate::clock::LATTICE_UNITS_PER_CLOCK;
use crate::format::{Field, C_SAMPLES_PER_LINE, YM_SAMPLES_PER_LINE};

/// YM 伝送標本の周期 [格子単位]（16.2 MHz）。
pub const YM_PERIOD: u32 = LATTICE_UNITS_PER_CLOCK;
/// C 伝送標本の画面上の周期 [格子単位]（4.05 MHz）。
pub const C_PERIOD: u32 = 24;
/// YM の左側の位相（クロック 107 の位置）。
pub const YM_LEFT: u32 = 2;
/// YM の右側の位相（左から 1/32.4 MHz = 3 単位）。
pub const YM_RIGHT: u32 = 5;
/// C のフレームオフセットのずれ（1/8.1 MHz）。
pub const C_FRAME_OFFSET: u32 = 12;
/// C の第 2 フィールドの固定ずれ（1/16.2 MHz、フィールドオフセット）。
pub const C_FIELD_OFFSET: u32 = 6;
/// YM フィールドオフセット（48.6 → 24.3 MHz）のずれ（1/48.6 MHz）。
pub const YM_FIELD_OFFSET: u32 = 2;

/// 制御信号の位相ビットと標本位置の対応の規約。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Convention {
    /// musecpp（実信号で確認済み）の規約。b9 = 0 のとき奇数ラインが右。
    #[default]
    Musecpp,
    /// 規格の文言どおりの規約。b9 = 1 のとき奇数ラインが右。Fig.3 の表はこの規約で b9 = 0, b10 = 0/1 に当たる。
    SpecText,
}

/// 1 フィールドの標本位相（制御信号の b1・b9・b10）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Phases {
    /// b1: YM フィールドオフセット位相。
    pub b1: bool,
    /// b9: YM フレームオフセット位相。
    pub b9: bool,
    /// b10: C フレームオフセット位相。
    pub b10: bool,
}

/// YM のライン上の先頭標本（クロック 107）の位置 [格子単位]。
pub fn ym_first_position(line: u16, b9: bool, conv: Convention) -> u32 {
    let odd = line % 2 == 1;
    let odd_right = match conv {
        Convention::Musecpp => !b9,
        Convention::SpecText => b9,
    };
    if odd == odd_right { YM_RIGHT } else { YM_LEFT }
}

/// YM の `index` 番目（0 始まり、クロック 107 + index）の標本位置。
pub fn ym_position(line: u16, index: usize, b9: bool, conv: Convention) -> u32 {
    debug_assert!(index < YM_SAMPLES_PER_LINE);
    ym_first_position(line, b9, conv) + YM_PERIOD * index as u32
}

/// YM のフィールドオフセット位相（24.3 MHz の中間格子、周期 4 単位）の位置。
///
/// 周波数変換（24.3 → 32.4 MHz）で伝送格子からは消えるので、デコーダがフィールド間補間で 48.6 MHz に
/// 戻すときにだけ使う。b1 = 1 を右とする（極性は未確認、TODO(spec)）。
pub fn ym_field_offset_position(b1: bool) -> u32 {
    if b1 { YM_FIELD_OFFSET } else { 0 }
}

/// C のライン上の先頭標本（クロック 12）の画面上の位置 [格子単位]。
pub fn c_first_position(line: u16, b10: bool, conv: Convention) -> u32 {
    let quotient_odd = (line / 2) % 2 == 1;
    let right = match conv {
        Convention::Musecpp => quotient_odd != b10,
        Convention::SpecText => quotient_odd == b10,
    };
    let field = match Field::of_line(line) {
        Field::First => 0,
        Field::Second => C_FIELD_OFFSET,
    };
    field + if right { C_FRAME_OFFSET } else { 0 }
}

/// C の `index` 番目（0 始まり、クロック 12 + index）の画面上の位置。
pub fn c_position(line: u16, index: usize, b10: bool, conv: Convention) -> u32 {
    debug_assert!(index < C_SAMPLES_PER_LINE);
    c_first_position(line, b10, conv) + C_PERIOD * index as u32
}

/// エンコーダが出す位相ビットの系列。
///
/// - b1 はフィールドごとに反転する（フィールドオフセット）。
/// - b9・b10 はどちらも「フレームごとに反転する位相」と「第 2 フィールドか」の排他的論理和になり、
///   フィールドごとに 0 → 1 → 1 → 0 と並ぶ。ハイビジョン LD の実信号（Sony Test Disc、Ursa Minor Blue）の
///   制御信号がこの系列だった。b10 については、判定に絶対ライン番号を使うことからも説明できる
///   （第 1・第 2 フィールドの対応ラインは 562 離れ、562/2 = 281 が奇数）。
///   b9 は Fig.3 の図からは「第 2 フィールドも同じ位置」と読めたが、実信号に合わせた。
///
/// 初期値の組み合わせは規格に書かれていないので、エンコーダ側で任意に決めて制御信号で伝える。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PhaseSequence {
    /// フィールド 0 の b1。
    pub b1: bool,
    /// フレーム 0 の第 1 フィールドの b9。
    pub b9: bool,
    /// フレーム 0 の C フレーム位相（第 1 フィールドの b10）。
    pub c_frame: bool,
}

impl PhaseSequence {
    /// フィールド通し番号 `field_index`（0 = フレーム 0 の第 1 フィールド）の位相ビット。
    pub fn phases(&self, field_index: u64) -> Phases {
        let second = field_index % 2 == 1;
        let odd_frame = (field_index / 2) % 2 == 1;
        Phases {
            b1: self.b1 ^ second,
            b9: (self.b9 ^ odd_frame) ^ second,
            b10: (self.c_frame ^ odd_frame) ^ second,
        }
    }

    /// `field_index` が第 2 フィールドかどうか。
    pub fn field(field_index: u64) -> Field {
        if field_index.is_multiple_of(2) { Field::First } else { Field::Second }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Fig.3 の表は規格の文言の規約で b9 = 0、第 1 フィールド b10 = 0、第 2 フィールド b10 = 1 に当たる。
    #[test]
    fn reproduces_fig3_table_in_spec_convention() {
        let conv = Convention::SpecText;
        for (line, pos) in [(47, 2), (48, 5), (49, 2), (50, 5), (609, 2), (610, 5), (611, 2), (612, 5)] {
            assert_eq!(ym_first_position(line, false, conv), pos, "YM line {line}");
        }
        for (line, pos) in [(43, 0), (44, 12), (45, 12), (46, 0)] {
            assert_eq!(c_first_position(line, false, conv), pos, "C line {line}");
        }
        for (line, pos) in [(605, 6), (606, 18), (607, 18), (608, 6)] {
            assert_eq!(c_first_position(line, true, conv), pos, "C line {line}");
        }
    }

    #[test]
    fn musecpp_convention_is_inverted_polarity() {
        for line in 43..=50 {
            for bit in [false, true] {
                if (47..=50).contains(&line) {
                    assert_eq!(
                        ym_first_position(line, bit, Convention::Musecpp),
                        ym_first_position(line, !bit, Convention::SpecText)
                    );
                }
                assert_eq!(
                    c_first_position(line, bit, Convention::Musecpp),
                    c_first_position(line, !bit, Convention::SpecText)
                );
            }
        }
    }

    /// 同じ相対ラインの YM は 2 フレームで 32.4 MHz 格子（3 単位）を埋める。
    #[test]
    fn ym_fills_32_4_grid_over_two_frames() {
        for conv in [Convention::Musecpp, Convention::SpecText] {
            let seq = PhaseSequence::default();
            for row in [0u16, 1, 2, 3, 100] {
                let mut set = BTreeSet::new();
                for fi in [0u64, 2] {
                    let line = PhaseSequence::field(fi).ym_line(row);
                    let p = seq.phases(fi);
                    for i in 0..4 {
                        set.insert(ym_position(line, i, p.b9, conv));
                    }
                }
                let expected: BTreeSet<u32> = (0..8).map(|k| set.first().unwrap() + 3 * k).collect();
                assert_eq!(set, expected, "row {row} {conv:?}");
            }
        }
    }

    /// 同じ相対ラインの C は 4 フィールドで 16.2 MHz 格子（6 単位）を埋める。
    #[test]
    fn c_fills_16_2_grid_over_four_fields() {
        for conv in [Convention::Musecpp, Convention::SpecText] {
            for start in [false, true] {
                let seq = PhaseSequence { c_frame: start, ..Default::default() };
                for row in 0u16..8 {
                    let mut set = BTreeSet::new();
                    for fi in 0u64..4 {
                        let line = PhaseSequence::field(fi).c_line(row);
                        let p = seq.phases(fi);
                        for i in 0..3 {
                            set.insert(c_position(line, i, p.b10, conv));
                        }
                    }
                    let expected: BTreeSet<u32> = (0..12).map(|k| 6 * k).collect();
                    assert_eq!(set, expected, "row {row} start {start} {conv:?}");
                }
            }
        }
    }

    #[test]
    fn same_color_lines_two_apart_are_offset_by_8_1_mhz() {
        let conv = Convention::Musecpp;
        for b10 in [false, true] {
            for line in [43u16, 44, 605, 606] {
                let a = c_first_position(line, b10, conv);
                let b = c_first_position(line + 2, b10, conv);
                assert_eq!(a.abs_diff(b), C_FRAME_OFFSET);
            }
        }
    }

    /// ハイビジョン LD の実信号で復号した制御信号の系列（b1 b9 b10）: 100, 011, 111, 000, 100, ...
    #[test]
    fn phase_sequence_matches_real_ld_signal() {
        let seq = PhaseSequence { b1: true, b9: false, c_frame: false };
        let bits = |p: Phases| (p.b1 as u8, p.b9 as u8, p.b10 as u8);
        let got: Vec<_> = (0..8).map(|i| bits(seq.phases(i))).collect();
        let expected = [(1, 0, 0), (0, 1, 1), (1, 1, 1), (0, 0, 0)];
        for (i, g) in got.iter().enumerate() {
            assert_eq!(*g, expected[i % 4], "field {i}");
        }
    }
}
