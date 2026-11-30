//! 伝送制御信号（§3.2.10.3, Table 3）。
//!
//! 32 ビットを 4 ビットずつ 8 群に分け、各群を (8,4) 拡大ハミング符号で 8 ビット語にする。
//! 左 4 ビットが情報、右 4 ビットが検査ビットで、左から送る。1 ビットは 2 クロック幅の NRZ（1 = 239、0 = 16）。
//!
//! 配置（musecpp が実信号で確認）: 制御ライン（第 1 フィールド 559–563、第 2 フィールド 1121–1125）の
//! クロック 20 から 16 クロックの語を 1 ラインに 5 語、5 ラインで計 25 語。8 語を 3 回繰り返し（24 語）、
//! 残り 1 語は未使用。受信側は語ごとに 1 ビット訂正し、3 回分の多数決をとる。
//!
//! 制御信号は、それを含むフィールドの **次のフィールド** に対して有効（Fig.1 Note 1）。

use crate::format::level;

/// 制御語のビット数。
pub const CONTROL_BITS: usize = 32;
/// 符号語の数（4 ビット × 8 群）。
pub const CODEWORDS: usize = 8;
/// 繰り返し回数。
pub const REPEATS: usize = 3;
/// 制御ライン 5 本に入る符号語の数。
pub const SLOTS: usize = 25;
/// 1 ラインに入る符号語の数。
pub const SLOTS_PER_LINE: usize = 5;
/// 最初の符号語の開始クロック。
pub const START_CLOCK: u16 = 20;
/// 1 ビットのクロック数。
pub const CLOCKS_PER_BIT: usize = 2;
/// 1 符号語のクロック数。
pub const CLOCKS_PER_CODEWORD: usize = 8 * CLOCKS_PER_BIT;
/// 未使用スロットに入れる符号語（TODO(spec): 規格に記述なし）。
pub const UNUSED_SLOT: u8 = 0;

/// 32 ビットの制御語（Table 3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ControlWord {
    /// b1: YM フィールドオフセット位相。
    pub ym_field_phase: bool,
    /// b2–b5: 水平動きベクトル（−8〜+7、32.4 MHz の 1 クロック単位、右向きが正）。
    pub motion_h: i8,
    /// b6–b8: 垂直動きベクトル（−4〜+3 ライン、下向きが正）。
    pub motion_v: i8,
    /// b9: YM フレームオフセット位相。
    pub ym_frame_phase: bool,
    /// b10: C フレームオフセット位相。
    pub c_frame_phase: bool,
    /// b11–b12: デコーダのノイズリデューサ制御（0〜3、大きいほど強い）。
    pub noise_reduction: u8,
    /// b13: エンコーダで等化中。
    pub equalizing: bool,
    /// b14: 動き検出感度を低くする。
    pub low_motion_sensitivity: bool,
    /// b15: 2 フレーム動き検出を禁止する。
    pub inhibit_two_frame_detection: bool,
    /// b16–b18: 動き情報（0 通常、1 完全静止、2 わずかに動き、3 シーンチェンジ、4–7 動きの程度）。
    pub motion_info: u8,
    /// b19: 受信モード（false 標準、true 非標準）。
    pub nonstandard_reception: bool,
    /// b20: 変調モード（false FM、true AM）。
    pub am_modulation: bool,
    /// b21–b23: 拡張（未定義）。
    pub extension_a: u8,
    /// b24: 静止画モード。
    pub still_picture: bool,
    /// b25–b32: 拡張（静止画モードで使う）。
    pub extension_b: u8,
}

fn field(bits: u32, first: u32, len: u32) -> u32 {
    (bits >> (first - 1)) & ((1 << len) - 1)
}

fn sign_extend(v: u32, len: u32) -> i8 {
    let shift = 8 - len;
    ((v as u8) << shift) as i8 >> shift
}

impl ControlWord {
    /// ビット列にする。ビット `n-1` が b`n`（b1 が LSB）。多ビット項目は番号の小さい側が LSB。
    pub fn to_bits(&self) -> u32 {
        debug_assert!((-8..=7).contains(&self.motion_h));
        debug_assert!((-4..=3).contains(&self.motion_v));
        let mut b = 0u32;
        let mut put = |first: u32, len: u32, v: u32| b |= (v & ((1 << len) - 1)) << (first - 1);
        put(1, 1, self.ym_field_phase as u32);
        put(2, 4, self.motion_h as u8 as u32);
        put(6, 3, self.motion_v as u8 as u32);
        put(9, 1, self.ym_frame_phase as u32);
        put(10, 1, self.c_frame_phase as u32);
        put(11, 2, self.noise_reduction as u32);
        put(13, 1, self.equalizing as u32);
        put(14, 1, self.low_motion_sensitivity as u32);
        put(15, 1, self.inhibit_two_frame_detection as u32);
        put(16, 3, self.motion_info as u32);
        put(19, 1, self.nonstandard_reception as u32);
        put(20, 1, self.am_modulation as u32);
        put(21, 3, self.extension_a as u32);
        put(24, 1, self.still_picture as u32);
        put(25, 8, self.extension_b as u32);
        b
    }

    /// [`Self::to_bits`] の逆。
    pub fn from_bits(b: u32) -> Self {
        Self {
            ym_field_phase: field(b, 1, 1) != 0,
            motion_h: sign_extend(field(b, 2, 4), 4),
            motion_v: sign_extend(field(b, 6, 3), 3),
            ym_frame_phase: field(b, 9, 1) != 0,
            c_frame_phase: field(b, 10, 1) != 0,
            noise_reduction: field(b, 11, 2) as u8,
            equalizing: field(b, 13, 1) != 0,
            low_motion_sensitivity: field(b, 14, 1) != 0,
            inhibit_two_frame_detection: field(b, 15, 1) != 0,
            motion_info: field(b, 16, 3) as u8,
            nonstandard_reception: field(b, 19, 1) != 0,
            am_modulation: field(b, 20, 1) != 0,
            extension_a: field(b, 21, 3) as u8,
            still_picture: field(b, 24, 1) != 0,
            extension_b: field(b, 25, 8) as u8,
        }
    }
}

/// (8,4) 拡大ハミング符号の生成行列（Table 3 の注）。各行の MSB が送信順で最初のビット。
pub const GENERATOR: [u8; 4] = [0b1000_1011, 0b0100_1110, 0b0010_1101, 0b0001_0111];

/// 4 ビットの情報（MSB = 送信順で最初 = 番号の小さいビット）を 8 ビット符号語にする。
pub fn hamming_encode(nibble: u8) -> u8 {
    GENERATOR.iter().enumerate().filter(|&(i, _)| nibble & (0b1000 >> i) != 0).fold(0, |acc, (_, &row)| acc ^ row)
}

/// 符号語の復号結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HammingResult {
    /// 誤りなし。
    Ok(u8),
    /// 1 ビット誤りを訂正した。
    Corrected(u8),
    /// 2 ビット以上の誤りを検出した（訂正不能）。
    Uncorrectable,
}

/// 8 ビット符号語を復号する（最小距離復号）。
pub fn hamming_decode(word: u8) -> HammingResult {
    let (nibble, dist) = (0u8..16).map(|n| (n, (hamming_encode(n) ^ word).count_ones())).min_by_key(|&(_, d)| d).unwrap();
    match dist {
        0 => HammingResult::Ok(nibble),
        1 => HammingResult::Corrected(nibble),
        _ => HammingResult::Uncorrectable,
    }
}

/// 送信順のビット位置で b`4g+1`..b`4g+4` を 4 ビット情報にする（b`4g+1` が MSB）。
fn nibble_of(bits: u32, group: usize) -> u8 {
    let mut n = 0u8;
    for j in 0..4 {
        if bits >> (4 * group + j) & 1 != 0 {
            n |= 0b1000 >> j;
        }
    }
    n
}

fn bits_of(nibble: u8, group: usize) -> u32 {
    (0..4).filter(|&j| nibble & (0b1000 >> j) != 0).map(|j| 1u32 << (4 * group + j)).sum()
}

/// 制御語を 25 スロットの符号語列にする。
pub fn encode_slots(word: &ControlWord) -> [u8; SLOTS] {
    let bits = word.to_bits();
    let mut slots = [UNUSED_SLOT; SLOTS];
    for (s, slot) in slots.iter_mut().take(CODEWORDS * REPEATS).enumerate() {
        *slot = hamming_encode(nibble_of(bits, s % CODEWORDS));
    }
    slots
}

/// スロット `slot`（0〜24）の制御ライン内の位置: (制御ライン先頭からのライン数, 開始クロック)。
pub fn slot_position(slot: usize) -> (u16, u16) {
    debug_assert!(slot < SLOTS);
    let line = (slot / SLOTS_PER_LINE) as u16;
    let clock = START_CLOCK + ((slot % SLOTS_PER_LINE) * CLOCKS_PER_CODEWORD) as u16;
    (line, clock)
}

/// 符号語を 16 クロックの NRZ レベル列にする。
pub fn codeword_to_levels(word: u8) -> [f32; CLOCKS_PER_CODEWORD] {
    let mut out = [level::LOW; CLOCKS_PER_CODEWORD];
    for (i, v) in out.iter_mut().enumerate() {
        if word & (0x80 >> (i / CLOCKS_PER_BIT)) != 0 {
            *v = level::HIGH;
        }
    }
    out
}

/// 16 クロックのレベル列を符号語に戻す。各ビット 2 クロックの平均をグレー（128）としきい値比較する。
pub fn levels_to_codeword(levels: &[f32]) -> u8 {
    debug_assert!(levels.len() >= CLOCKS_PER_CODEWORD);
    let mut w = 0u8;
    for bit in 0..8 {
        let s = &levels[bit * CLOCKS_PER_BIT..(bit + 1) * CLOCKS_PER_BIT];
        if s.iter().sum::<f32>() / CLOCKS_PER_BIT as f32 > level::GRAY {
            w |= 0x80 >> bit;
        }
    }
    w
}

/// 制御信号の復号結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    /// 復号した制御語。
    pub word: ControlWord,
    /// 1 ビット訂正した符号語の数。
    pub corrected: u32,
    /// 訂正不能だった符号語の数。
    pub uncorrectable: u32,
    /// 3 回分すべてが訂正不能で値を決められなかった群の数（その群は 0 とする）。
    pub lost_groups: u32,
}

/// 25 スロットの符号語列を復号する。語ごとに訂正し、群ごとに 3 回分のビット多数決をとる。
pub fn decode_slots(slots: &[u8; SLOTS]) -> Decoded {
    let (mut corrected, mut uncorrectable, mut lost_groups) = (0, 0, 0);
    let mut bits = 0u32;
    for g in 0..CODEWORDS {
        let mut votes = [0i32; 4];
        let mut valid = 0;
        for r in 0..REPEATS {
            let n = match hamming_decode(slots[r * CODEWORDS + g]) {
                HammingResult::Ok(n) => n,
                HammingResult::Corrected(n) => {
                    corrected += 1;
                    n
                }
                HammingResult::Uncorrectable => {
                    uncorrectable += 1;
                    continue;
                }
            };
            valid += 1;
            for (j, v) in votes.iter_mut().enumerate() {
                *v += if n & (0b1000 >> j) != 0 { 1 } else { -1 };
            }
        }
        if valid == 0 {
            lost_groups += 1;
            continue;
        }
        // 同数（有効 2 回で食い違い）のときは先に届いた方を採る
        let first = (0..REPEATS).find_map(|r| match hamming_decode(slots[r * CODEWORDS + g]) {
            HammingResult::Ok(n) | HammingResult::Corrected(n) => Some(n),
            HammingResult::Uncorrectable => None,
        });
        let mut nibble = 0u8;
        for (j, &v) in votes.iter().enumerate() {
            let one = if v == 0 { first.unwrap() & (0b1000 >> j) != 0 } else { v > 0 };
            if one {
                nibble |= 0b1000 >> j;
            }
        }
        bits |= bits_of(nibble, g);
    }
    Decoded { word: ControlWord::from_bits(bits), corrected, uncorrectable, lost_groups }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_word() -> ControlWord {
        ControlWord {
            ym_field_phase: true,
            motion_h: -5,
            motion_v: 3,
            ym_frame_phase: false,
            c_frame_phase: true,
            noise_reduction: 2,
            equalizing: true,
            low_motion_sensitivity: false,
            inhibit_two_frame_detection: true,
            motion_info: 6,
            nonstandard_reception: false,
            am_modulation: true,
            extension_a: 5,
            still_picture: true,
            extension_b: 0xA5,
        }
    }

    #[test]
    fn bit_layout_matches_table3() {
        let w = ControlWord { ym_field_phase: true, ..Default::default() };
        assert_eq!(w.to_bits(), 1);
        // 水平ベクトル −1 は b2–b5 がすべて 1
        let w = ControlWord { motion_h: -1, ..Default::default() };
        assert_eq!(w.to_bits(), 0b11110);
        // 垂直ベクトル +1 は b6 のみ（LSB）
        let w = ControlWord { motion_v: 1, ..Default::default() };
        assert_eq!(w.to_bits(), 1 << 5);
        let w = ControlWord { c_frame_phase: true, ..Default::default() };
        assert_eq!(w.to_bits(), 1 << 9);
        let w = ControlWord { extension_b: 0x80, ..Default::default() };
        assert_eq!(w.to_bits(), 1 << 31);
        let w = sample_word();
        assert_eq!(ControlWord::from_bits(w.to_bits()), w);
        for h in -8..=7 {
            for v in -4..=3 {
                let w = ControlWord { motion_h: h, motion_v: v, ..Default::default() };
                assert_eq!(ControlWord::from_bits(w.to_bits()), w);
            }
        }
    }

    #[test]
    fn hamming_code_has_distance_four() {
        let codes: Vec<u8> = (0..16).map(hamming_encode).collect();
        for (i, &a) in codes.iter().enumerate() {
            assert_eq!(a >> 4, i as u8, "systematic");
            for &b in &codes[i + 1..] {
                assert!((a ^ b).count_ones() >= 4);
            }
        }
        assert_eq!(hamming_encode(0b1000), GENERATOR[0]);
        assert_eq!(hamming_encode(0b0001), GENERATOR[3]);
    }

    #[test]
    fn hamming_corrects_one_and_detects_two() {
        for n in 0..16u8 {
            let c = hamming_encode(n);
            assert_eq!(hamming_decode(c), HammingResult::Ok(n));
            for i in 0..8 {
                assert_eq!(hamming_decode(c ^ (1 << i)), HammingResult::Corrected(n));
                for j in i + 1..8 {
                    assert_eq!(hamming_decode(c ^ (1 << i) ^ (1 << j)), HammingResult::Uncorrectable);
                }
            }
        }
    }

    #[test]
    fn slots_round_trip_through_levels() {
        let w = sample_word();
        let slots = encode_slots(&w);
        let mut rx = [0u8; SLOTS];
        for (s, &c) in slots.iter().enumerate() {
            rx[s] = levels_to_codeword(&codeword_to_levels(c));
        }
        let d = decode_slots(&rx);
        assert_eq!(d.word, w);
        assert_eq!((d.corrected, d.uncorrectable, d.lost_groups), (0, 0, 0));
    }

    #[test]
    fn majority_vote_survives_one_destroyed_copy() {
        let w = sample_word();
        let mut slots = encode_slots(&w);
        // 1 回目の全語を 2 ビット誤り、2 回目の全語を 1 ビット誤りにする
        for s in 0..CODEWORDS {
            slots[s] ^= 0b1000_0001;
            slots[CODEWORDS + s] ^= 0b0010_0000;
        }
        let d = decode_slots(&slots);
        assert_eq!(d.word, w);
        assert_eq!(d.corrected, CODEWORDS as u32);
        assert_eq!(d.uncorrectable, CODEWORDS as u32);
        assert_eq!(d.lost_groups, 0);
    }

    #[test]
    fn slot_positions_fill_c_region() {
        assert_eq!(slot_position(0), (0, 20));
        assert_eq!(slot_position(4), (0, 84));
        assert_eq!(slot_position(5), (1, 20));
        assert_eq!(slot_position(24), (4, 84));
        // 最後の語はクロック 99 で終わり、C 区間（12–105）に収まる
        assert!(84 + CLOCKS_PER_CODEWORD as u16 - 1 <= *crate::format::C_CLOCKS.end());
    }
}
