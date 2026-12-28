//! 漢字 ROM の字形: jiskan16 / jiskan24 (JIS X 0208-1983) と、組にする半角 (JIS X 0201 の英数字とカナ)。
//!
//! 出典とデータの形式は `fonts/README.md`。

use rarvs_jtes::{code::jis_of, font::glyph16};

static JISKAN24: &[u8; 94 * 94 * 72] = include_bytes!("../fonts/jiskan24.bin");
static ROMAN16: &[u8; 192 * 16] = include_bytes!("../fonts/8x16rk.bin");
static ROMAN24: &[u8; 192 * 48] = include_bytes!("../fonts/12x24rk.bin");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jis {
    Dots16,
    Dots24,
}

impl Jis {
    /// 1 字の行数。全角の幅と同じで、半角はその半分
    pub fn height(self) -> usize {
        match self {
            Jis::Dots16 => 16,
            Jis::Dots24 => 24,
        }
    }

    /// ベースラインより上の行数
    pub fn ascent(self) -> usize {
        self.height() - 2
    }

    /// 字形 (点いているドットは 1) と幅。ない字は None
    pub fn glyph(self, ch: char) -> Option<(Vec<u8>, usize)> {
        let h = self.height();
        if let Some(i) = roman_index(ch) {
            let (data, bytes): (&[u8], usize) = match self {
                Jis::Dots16 => (ROMAN16, 1),
                Jis::Dots24 => (ROMAN24, 2),
            };
            return Some((unpack(&data[i * h * bytes..][..h * bytes], bytes, h / 2), h / 2));
        }
        if ch == '\u{3000}' {
            return Some((vec![0; h * h], h));
        }
        // JIS の同じ字に、Unicode では 2 通りの当て方がある
        let ch = match ch {
            '〜' => '～',
            '−' => '－',
            '‖' => '∥',
            c => c,
        };
        let (row, cell) = jis_of(ch)?;
        let dots = match self {
            Jis::Dots16 => unpack(&glyph16(row, cell)?.map(u16::to_be_bytes).concat(), 2, h),
            Jis::Dots24 => {
                let at = ((row - 0x21) as usize * 94 + (cell - 0x21) as usize) * 72;
                unpack(JISKAN24.get(at..at + 72)?, 3, h)
            }
        };
        // 字形のない区点は、すべて 0
        dots.contains(&1).then_some((dots, h))
    }
}

/// 半角のデータの中の番号 (0x20 が 0)。0x5C は円記号なので、`\` はない
fn roman_index(ch: char) -> Option<usize> {
    let code = match ch {
        '¥' => 0x5C,
        '\\' => return None,
        ' '..='~' => ch as usize,
        '｡'..='ﾟ' => ch as usize - 0xFF61 + 0xA1,
        _ => return None,
    };
    Some(code - 0x20)
}

/// 1 行 `bytes` バイト (最上位ビットが左) のビット列を、左の `w` 列だけ 1 ドット 1 バイトに開く
fn unpack(data: &[u8], bytes: usize, w: usize) -> Vec<u8> {
    data.chunks_exact(bytes).flat_map(|row| (0..w).map(move |x| row[x / 8] >> (7 - x % 8) & 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_kanji_kana_and_half_width() {
        for font in [Jis::Dots16, Jis::Dots24] {
            let h = font.height();
            for ch in "再生標準録画早送巻戻、。あア亜瑤Ａ１〜～−－\u{3000}".chars() {
                let (dots, w) = font.glyph(ch).unwrap_or_else(|| panic!("{ch}"));
                assert_eq!((w, dots.len()), (h, h * h), "{ch}");
            }
            for ch in (' '..='~').filter(|&c| c != '\\').chain('｡'..='ﾟ').chain(['¥']) {
                let (dots, w) = font.glyph(ch).unwrap_or_else(|| panic!("{ch}"));
                assert_eq!((w, dots.len()), (h / 2, h * h / 2), "{ch}");
                assert_eq!(dots.contains(&1), ch != ' ', "{ch}");
            }
            assert!("\\▶é😀①".chars().all(|c| font.glyph(c).is_none()));
        }
    }

    /// 「一」は横 1 本。バイトの並びを取り違えると崩れる
    #[test]
    fn the_bits_are_in_order() {
        for font in [Jis::Dots16, Jis::Dots24] {
            let (dots, w) = font.glyph('一').unwrap();
            let longest = dots.chunks(w).map(|r| r.iter().filter(|&&d| d == 1).count()).max().unwrap();
            assert!(longest >= w - 3, "{longest}");
            assert!(dots.chunks(w).filter(|r| r.contains(&1)).count() <= 4);
        }
    }
}
