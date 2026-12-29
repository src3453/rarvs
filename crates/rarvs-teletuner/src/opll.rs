//! YM2413 (OPLL) と、付加音の音色・音高・音の強さとの対応。
//!
//! YM2413 はリセットでレジスタがすべて 0 になり、0x0E の D5 (R) も 0 なので、初めはメロディ 9 音のモードになる
//! (ヤマハのデータシート 1986-04、3・5 ページ)。付加音の基本機能はメロディ 6 音とリズム 5 音なので、ここでは
//! R を 1 にして、メロディ部をチャンネル 1〜6 (`ch` 0〜5)、リズム部を 7〜9 で鳴らす。
//! TU-TX100 が R をいつ切り替え、どのチャンネルを使うかは確かめていない。

use ymfm_sys::{ChipPtr, ffi};

/// 色副搬送波の周波数 [Hz]。YM2413 はこれで動かす
const CLOCK: f64 = 315.0e6 / 88.0;
/// 1 サンプルのクロック数
const DIVIDER: f64 = 72.0;
/// 出力のサンプルレート [Hz]
pub const RATE: f64 = CLOCK / DIVIDER;

/// メロディ部の数 (リズムモード)
pub const MELODY_CHANNELS: usize = 6;

/// 音量の刻み [dB]
const VOLUME_STEP_DB: i32 = 3;

/// 固定音色の番号。基本機能の 9 音色は名前がそのまま一致する。
/// 追加機能のうち同じ名前の固定音色がないものは、同じ中分類の基本の音色で代える (告示には対応の定めがない)
pub fn patch(voice: [u8; 4]) -> Option<u8> {
    Some(match voice {
        [1, 0, ..] => 1,
        [1, 1, 0, 1] => 15,
        [1, 1, 0, 2] => 11,
        [1, 1, ..] | [5, ..] => 2,
        [1, 2, ..] => 3,
        [2, 0, ..] | [6, ..] => 4,
        [2, 1, ..] => 5,
        [2, 2, ..] => 6,
        [2, 3, 0, 2] => 9,
        [2, 3, ..] => 7,
        [3, ..] => 8,
        [4, ..] => 12,
        _ => return None,
    })
}

/// リズム音
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drum {
    HiHat = 0,
    TopCymbal = 1,
    Tom = 2,
    Snare = 3,
    Bass = 4,
}

/// リズム部の音色。追加機能のものは近いもので代える
pub fn drum(voice: [u8; 4]) -> Option<Drum> {
    Some(match voice {
        [1, 1, ..] | [5, ..] => Drum::Bass,
        [1, ..] | [4, ..] | [6, ..] => Drum::Snare,
        [2, ..] => Drum::Tom,
        [3, 1, ..] => Drum::HiHat,
        [3, ..] => Drum::TopCymbal,
        _ => return None,
    })
}

/// 相対レベル [dB] → 音量レジスタ (0 = 最大、15 = −45 dB)
pub fn volume(level_db: i8) -> u8 {
    ((-(level_db as i32) + VOLUME_STEP_DB / 2).max(0) / VOLUME_STEP_DB).min(15) as u8
}

/// 周波数 → (F-number、ブロック)。F-number は 1 オクターブぶんの表 (C♯ 181 〜 C 343) の範囲から選ぶ。
/// `assumed_rate` は F-number の計算に使うサンプルレートで、[`RATE`] と違えば音がその比だけずれる
pub fn pitch(hz: f64, assumed_rate: f64) -> (u16, u8) {
    /// 表の最後 (C) と次の C♯ (× 2) の間
    const TOP: f64 = 353.0;
    let at = |block: u8| hz * f64::from(1u32 << (19 - block)) / assumed_rate;
    let block = (0..7).find(|&b| at(b) < TOP).unwrap_or(7);
    (at(block).round().min(511.0) as u16, block)
}

pub struct Opll {
    chip: ChipPtr,
    /// メロディ部の、キーオンを除いた 0x20 番台の値
    key_block: [u8; MELODY_CHANNELS],
    rhythm: u8,
    /// リズム音の音量 (0x36〜0x38)
    drum_volume: [u8; 3],
}

impl Default for Opll {
    fn default() -> Self {
        let chip = ffi::create_chip(ffi::ChipType::Ym2413, CLOCK.round() as u32);
        let mut o = Opll { chip, key_block: [0; MELODY_CHANNELS], rhythm: 0, drum_volume: [0; 3] };
        o.reset();
        o
    }
}

impl Opll {
    /// 音をすべて止め、リズムモードにする
    pub fn reset(&mut self) {
        self.chip.pin_mut().reset();
        self.key_block = [0; MELODY_CHANNELS];
        self.rhythm = 0x20;
        self.drum_volume = [0; 3];
        self.write(0x0E, self.rhythm);
        // 音色 0 (ユーザー音色) は [`Opll::damp`] に使う。両方のオペレーターを最も速く減衰させる
        for (reg, value) in (0..).zip([0x10, 0x10, 0x3F, 0x00, 0xFF, 0xFF, 0xFF, 0xFF]) {
            self.write(reg, value);
        }
        // リズム音の音程。YM2413 のマニュアルの推奨値として広く使われているもの
        for (reg, value) in [(0x16, 0x20), (0x17, 0x50), (0x18, 0xC0), (0x26, 0x05), (0x27, 0x05), (0x28, 0x01)] {
            self.write(reg, value);
        }
    }

    fn write(&mut self, reg: u8, value: u8) {
        self.chip.pin_mut().write(0, reg);
        self.chip.pin_mut().write(1, value);
    }

    pub fn key_on(&mut self, ch: usize, patch: u8, volume: u8, (fnum, block): (u16, u8)) {
        let c = ch as u8;
        self.key_block[ch] = block << 1 | (fnum >> 8) as u8;
        self.write(0x10 + c, fnum as u8);
        self.write(0x30 + c, patch << 4 | volume);
        self.write(0x20 + c, 0x10 | self.key_block[ch]);
    }

    pub fn key_off(&mut self, ch: usize) {
        self.write(0x20 + ch as u8, self.key_block[ch]);
    }

    /// 余韻を残さずに消す。キーは押したままになるので、次のキーオンの前に [`Opll::key_off`] で離す。
    ///
    /// 前の音が残っているうちにキーオンすると、ymfm は 2 つのオペレーターを別々に絞ってから立ち上げるので、
    /// 位相の関係が音ごとにずれて音色が変わる。TU-TX100 の録音では、続けて鳴らしても音色は変わらない。
    /// キーオンの前にこれで両方を消しておくと、同時に立ち上がる。変調側はキーオフでは減衰しないので、
    /// キーを押した状態で、減衰の速い音色 0 に切り替えて消す
    pub fn damp(&mut self, ch: usize) {
        self.write(0x30 + ch as u8, 0x0F);
        self.write(0x20 + ch as u8, 0x10 | self.key_block[ch]);
    }

    pub fn drum_on(&mut self, drum: Drum, volume: u8) {
        // 0x36: 下位 BD。0x37: 上位 HH・下位 SD。0x38: 上位 TOM・下位 TOP-CY
        let (i, shift) = match drum {
            Drum::Bass => (0, 0),
            Drum::HiHat => (1, 4),
            Drum::Snare => (1, 0),
            Drum::Tom => (2, 4),
            Drum::TopCymbal => (2, 0),
        };
        self.drum_volume[i] = self.drum_volume[i] & !(15 << shift) | volume << shift;
        self.write(0x36 + i as u8, self.drum_volume[i]);
        self.rhythm |= 1 << drum as u8;
        self.write(0x0E, self.rhythm);
    }

    pub fn drum_off(&mut self, drum: Drum) {
        self.rhythm &= !(1 << drum as u8);
        self.write(0x0E, self.rhythm);
    }

    /// 1 サンプル ([`RATE`])。メロディ出力とリズム出力の和
    pub fn sample(&mut self) -> f32 {
        let mut out = [0i32; 2];
        self.chip.pin_mut().generate(&mut out);
        (out[0] + out[1]) as f32 / 32768.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hz(note: i32) -> f64 {
        440.0 * (f64::from(note - 69) / 12.0).exp2()
    }

    /// TU-TX100 の録音から求めた F-number (C 343、D 384、E 432、G 257)。D と E は 2 倍で測っている
    #[test]
    fn pitch_matches_the_recorded_tuner() {
        for (note, fnum, block) in [(60, 343, 3), (62, 192, 4), (64, 216, 4), (67, 257, 4), (72, 343, 4)] {
            assert_eq!(pitch(hz(note), 50_000.0), (fnum, block), "note {note}");
        }
    }

    /// 88 音のすべてが、正しいレートなら ±5 セントに入る
    #[test]
    fn every_key_fits() {
        for note in 21..=108 {
            let (f, b) = pitch(hz(note), RATE);
            let got = f64::from(f) * RATE / f64::from(1u32 << (19 - b));
            let cents = 1200.0 * (got / hz(note)).log2();
            assert!(f < 512 && cents.abs() < 5.0, "note {note}: {f} {b} {cents}");
        }
    }

    #[test]
    fn levels_map_to_volume_steps() {
        assert_eq!([0, -3, -12, -45, -60, 15].map(volume), [0, 1, 4, 15, 15, 0]);
    }
}
