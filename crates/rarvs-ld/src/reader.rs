//! 再生信号の垂直帰線区間から、LaserDisc の 24-bit コードを読む ([`crate::vbi`] の逆)。
//!
//! CAV はピクチャ番号、CLV は時間 (時・分) とその中の秒・フレームが、ライン 16〜18 か 279〜281 (PAL は 329〜331) にある。
//! どれもフレームの片方のフィールドにしか入っていないので、[`LdReader`] が次のコードまで値を持っておく。

use crate::format::{LdTime, frame_at, spec};
use rarvs_composite::field::Field;
use rarvs_composite::timing::{Standard, TvStandard};

/// ディスクの上の位置
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LdAddress {
    /// CAV のピクチャ番号 (1 から)
    Picture(u32),
    /// CLV の時間。秒とフレームのコードがないディスクでは、分までしか分からない
    Time { hours: u8, minutes: u8, detail: Option<(u8, u8)> },
}

impl LdAddress {
    /// プログラムの先頭から何枚目のフレームか
    pub fn frame(self, s: &Standard) -> u64 {
        match self {
            LdAddress::Picture(n) => n.saturating_sub(1) as u64,
            LdAddress::Time { hours, minutes, detail } => {
                let (seconds, frame) = detail.unwrap_or_default();
                frame_at(LdTime { hours, minutes, seconds, frame }, s.is_pal())
            }
        }
    }
}

/// 読み取った値
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LdCode {
    pub address: Option<LdAddress>,
    pub chapter: Option<u8>,
}

/// 値を持っておくフィールド数。2-3 プルダウンのディスクでは、同じ絵が 3 フィールド続く
const HOLD: u32 = 4;

#[derive(Clone, Copy, Debug)]
struct Held<T> {
    value: Option<T>,
    age: u32,
}

impl<T> Default for Held<T> {
    fn default() -> Self {
        Self { value: None, age: 0 }
    }
}

impl<T: Copy> Held<T> {
    fn update(&mut self, new: Option<T>) -> Option<T> {
        self.age = if new.is_some() { 0 } else { self.age.saturating_add(1) };
        self.value = new.or(self.value.filter(|_| self.age < HOLD));
        self.value
    }
}

/// フィールドごとにコードを読み、片方のフィールドにしかない値をつなぐ
#[derive(Clone, Debug, Default)]
pub struct LdReader {
    picture: Held<u32>,
    time: Held<(u8, u8)>,
    detail: Held<(u8, u8)>,
    chapter: Held<u8>,
}

impl LdReader {
    /// 再生信号を 1 フィールド読む
    pub fn read(&mut self, field: &Field) -> LdCode {
        let (mut picture, mut time, mut detail, mut chapter) = (None, None, None, None);
        for v in field_codes(field).into_iter().flatten() {
            match parse(v, field.std) {
                Some(Code::Picture(n)) => picture = Some(n),
                Some(Code::Time(h, m)) => time = Some((h, m)),
                Some(Code::Detail(s, f)) => detail = Some((s, f)),
                Some(Code::Chapter(c)) => chapter = Some(c),
                None => {}
            }
        }
        let (time, detail) = (self.time.update(time), self.detail.update(detail));
        let picture = self.picture.update(picture);
        LdCode {
            address: time
                .map(|(hours, minutes)| LdAddress::Time { hours, minutes, detail })
                .or(picture.map(LdAddress::Picture)),
            chapter: self.chapter.update(chapter),
        }
    }
}

enum Code {
    Picture(u32),
    Time(u8, u8),
    Detail(u8, u8),
    Chapter(u8),
}

/// 十進の桁の並び。9 より大きい桁があれば None
fn bcd(v: u32, digits: u32) -> Option<u32> {
    (0..digits).rev().try_fold(0, |a, i| {
        let d = v >> (4 * i) & 15;
        (d < 10).then_some(10 * a + d)
    })
}

fn parse(v: u32, s: &Standard) -> Option<Code> {
    let fps = if s.is_pal() { 25 } else { 30 };
    if v & 0xF0_FF00 == 0xF0_DD00 {
        let (h, m) = (bcd(v >> 16 & 15, 1)?, bcd(v & 0xFF, 2)?);
        return (m < 60).then_some(Code::Time(h as u8, m as u8));
    }
    if v & 0xF0_0000 == 0xF0_0000 {
        // 万の桁は 7 まで。上のビットは番号ではない
        return bcd(v & 0x7_FFFF, 5).filter(|n| *n > 0).map(Code::Picture);
    }
    if v & 0xF0_F000 == 0x80_E000 {
        let tens = (v >> 16 & 15).checked_sub(10)?;
        let (sec, frame) = (10 * tens + bcd(v >> 8 & 15, 1)?, bcd(v & 0xFF, 2)?);
        return (sec < 60 && frame < fps).then_some(Code::Detail(sec as u8, frame as u8));
    }
    if v & 0xF0_0FFF == 0x80_0DDD {
        return bcd(v >> 12 & 0x7F, 2).map(|c| Code::Chapter(c as u8));
    }
    None
}

/// フィールドにある 3 本のラインのコード
fn field_codes(field: &Field) -> [Option<u32>; 3] {
    let s = field.std;
    let parity = field.parity as usize & 1;
    let lines = match (s.kind, parity) {
        (_, 0) => [16, 17, 18],
        (TvStandard::Ntsc, _) => [279, 280, 281],
        (TvStandard::Pal, _) => [329, 330, 331],
    };
    let codes = lines.map(|n: usize| {
        let l = (n - s.raster_first_line[parity]) * s.line_samples;
        slice_24(s, field.data.get(l..l + s.line_samples)?)
    });
    // 後の 2 本は同じコードの繰り返し (または別の種類のコード)。同じ種類で値が食い違えば、どちらも使わない
    let kind = |v: u32| if v >> 20 == 15 { 1 } else if v & 0xFFF == 0xDDD { 2 } else { 0 };
    match codes {
        [a, Some(b), Some(c)] if b != c && kind(b) == kind(c) && kind(b) != 0 => [a, None, None],
        c => c,
    }
}

/// 1 ラインから 24-bit バイフェーズコードを読む。どのビットの中央にも変わり目がなければ None
pub fn slice_24(s: &Standard, line: &[f32]) -> Option<u32> {
    let cell = spec(s.is_pal()).code_bit_s * s.fs;
    let h = s.line_samples as f32;
    // 1/4 ビットの移動平均で雑音と副搬送波を落とす
    let half = (cell * 0.125) as usize;
    let x: Vec<f32> = (0..line.len())
        .map(|n| {
            let w = &line[n.saturating_sub(half)..(n + half + 1).min(line.len())];
            w.iter().sum::<f32>() / w.len() as f32
        })
        .collect();
    // 0 と 1 は同じだけ出るので、上下の端の中央で切る
    let mut sorted = x[(0.2 * h) as usize..(0.9 * h) as usize].to_vec();
    sorted.sort_by(f32::total_cmp);
    let (lo, hi) = (sorted[sorted.len() / 10], sorted[sorted.len() * 9 / 10]);
    if hi - lo < 25.0 {
        return None;
    }
    let mid = 0.5 * (lo + hi);
    let cross = |n: usize| n as f32 - (x[n] - mid) / (x[n] - x[n - 1]);
    // 先頭のビットはいつも 1 なので、最初の立ち上がりがそのビットの中央
    let first = ((0.14 * h) as usize..(0.26 * h) as usize).find(|&n| x[n - 1] < mid && x[n] >= mid)?;
    let mut center = cross(first);
    let mut v = 0;
    for _ in 0..24 {
        let at = |t: f32| x.get(t.round().max(0.0) as usize).copied();
        let (a, b) = (at(center - 0.25 * cell)?, at(center + 0.25 * cell)?);
        if (a > mid) == (b > mid) || (b - a).abs() < 0.3 * (hi - lo) {
            return None;
        }
        v = v << 1 | (b > a) as u32;
        // 変わり目に位相を合わせ直す
        let near = (center - 0.25 * cell) as usize + 1..=(center + 0.25 * cell) as usize;
        if let Some(n) = near.into_iter().find(|&n| (x[n - 1] > mid) != (x[n] > mid)) {
            center += 0.3 * (cross(n) - center);
        }
        center += cell;
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::time_code;
    use crate::params::{LdDiscParams, LdDiscType};
    use crate::vbi::{status_code, write_24, write_field};
    use rarvs_composite::timing::{NTSC, PAL};
    use rarvs_core::rng::Rng;

    /// 書いたコードを、雑音と位置のずれがあっても読み戻せる
    #[test]
    fn slices_back_through_noise() {
        let mut rng = Rng::derive(1, 2, 3, 4);
        for s in [&NTSC, &PAL] {
            for code in [0xF4_3609, 0xF0_DD59, 0x8C_4DDD, 0x87_FFFF, status_code(&LdDiscParams::default())] {
                for start in [0.158f32, 0.172, 0.188] {
                    let mut y = vec![0f32; s.line_samples];
                    write_24(&mut y, s, code, (start * s.line_samples as f32) as usize);
                    y.iter_mut().for_each(|v| *v += 8.0 * rng.normal());
                    assert_eq!(slice_24(s, &y), Some(code), "{code:X}");
                }
            }
            // 雑音だけ・データの代わりに白いライン
            for level in [0.0, 100.0] {
                let y: Vec<f32> = (0..s.line_samples).map(|_| level + 20.0 * rng.normal()).collect();
                assert_eq!(slice_24(s, &y), None);
            }
        }
    }

    /// ディスクのコードから位置が分かり、先頭からのフレーム数に戻せる
    #[test]
    fn reads_the_address_in_both_fields() {
        for s in [&NTSC, &PAL] {
            for disc_type in [LdDiscType::Cav, LdDiscType::Clv] {
                let p = LdDiscParams { disc_type, chapter: 44, ..Default::default() };
                let mut reader = LdReader::default();
                for frame in [0, 1, 43_608] {
                    for parity in 0..2 {
                        let mut f = Field::new(s);
                        f.set_index(2 * frame + parity as u64);
                        write_field(s, &mut f, frame, parity, &p);
                        let code = reader.read(&f);
                        let address = code.address.unwrap();
                        assert_eq!(address.frame(s), frame, "{disc_type:?}");
                        let t = time_code(frame, s.is_pal());
                        let want = match disc_type {
                            LdDiscType::Cav => LdAddress::Picture(frame as u32 + 1),
                            LdDiscType::Clv => LdAddress::Time { hours: t.hours, minutes: t.minutes, detail: Some((t.seconds, t.frame)) },
                        };
                        assert_eq!(address, want);
                        assert!(parity == 0 || code.chapter == Some(44));
                    }
                }
                // コードがなくなれば、少しの間だけ値を持つ
                let blank = Field::new(s);
                assert!((0..HOLD - 2).all(|_| reader.read(&blank).address.is_some()));
                (0..2).for_each(|_| _ = reader.read(&blank));
                assert_eq!(reader.read(&blank), LdCode::default());
            }
        }
    }

    #[test]
    fn ignores_other_codes() {
        // リードイン・リードアウト・CLV・十進でない桁
        for v in [0x88_FFFF, 0x80_EEEE, 0x87_FFFF, 0xF1_2A45, 0xF0_DD75, 0xF0_0000] {
            assert!(parse(v, &NTSC).is_none(), "{v:X}");
        }
    }
}
