//! 受信機の文字発生器: JIS C 6226-1983 (JIS X 0208-1983) の 16 × 16 ドット字形 (jiskan16)。
//!
//! 字形の出典とライセンスは `fonts/README.md`。

static JISKAN16: &[u8; 94 * 94 * 32] = include_bytes!("../fonts/jiskan16.bin");

/// 区点 (0x21〜0x7E の 2 バイト) の字形。16 行、各行は最上位ビットが左。字形がなければ None
pub fn glyph16(row: u8, cell: u8) -> Option<[u16; 16]> {
    if !(0x21..=0x7E).contains(&row) || !(0x21..=0x7E).contains(&cell) {
        return None;
    }
    let o = ((row - 0x21) as usize * 94 + (cell - 0x21) as usize) * 32;
    let g: [u16; 16] = std::array::from_fn(|i| u16::from_be_bytes([JISKAN16[o + 2 * i], JISKAN16[o + 2 * i + 1]]));
    // 字形のない位置はすべて 0 (全角空白 1 区 1 点も 0 だが、空白なので同じ扱いでよい)
    g.iter().any(|&r| r != 0).then_some(g)
}

/// 字幕用符号 (漢字系集合の 93 区 88〜91 点)。告示 別表第二十号 別記第1 注2 の標準字形で、表示区画いっぱいの 16 × 24 ドット
const CAPTION_SYMBOLS: [[u16; 24]; 4] = [
    // 右へすぼまる 3 本線
    [
        0, 0, 0, 0, 0, 0x1E00, 0x0780, 0x01E0, 0x0078, 0x001E, 0, 0x1FFE, //
        0x1FFE, 0, 0x001E, 0x0078, 0x01E0, 0x0780, 0x1E00, 0, 0, 0, 0, 0,
    ],
    // 左へすぼまる 3 本線
    [
        0, 0, 0, 0, 0, 0x0078, 0x01E0, 0x0780, 0x1E00, 0x7800, 0, 0x7FF8, //
        0x7FF8, 0, 0x7800, 0x1E00, 0x0780, 0x01E0, 0x0078, 0, 0, 0, 0, 0,
    ],
    // 音符
    [
        0, 0, 0, 0x000E, 0x003E, 0x01F2, 0x01CE, 0x013E, 0x01F2, 0x01C2, 0x0102, 0x0102, //
        0x0102, 0x011A, 0x013E, 0x0D7E, 0x1F7C, 0x3F38, 0x3E00, 0x1C00, 0, 0, 0, 0,
    ],
    // 電話機
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0x07E0, 0x1FF8, 0x381C, 0x37EC, //
        0x3BDC, 0x3BDC, 0x07E0, 0x1C38, 0x3BDC, 0x3C3C, 0x3FFC, 0, 0, 0, 0, 0,
    ],
];

/// 字幕用符号の字形。24 行、各行は最上位ビットが左。ほかの区点なら None
pub fn caption_symbol(row: u8, cell: u8) -> Option<[u16; 24]> {
    if row != 0x7D {
        return None;
    }
    CAPTION_SYMBOLS.get(usize::from(cell.checked_sub(0x78)?)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_kanji_and_kana() {
        // あ (4 区 2 点)、亜 (16 区 1 点)、瑤 (84 区 4 点: 1983 年版で追加された字)
        for (r, c) in [(0x24, 0x22), (0x30, 0x21), (0x74, 0x24)] {
            assert!(glyph16(r, c).is_some(), "{r:x} {c:x}");
        }
        // 未定義の位置 (2 区 15 点) と、1990 年版で追加された 84 区 5 点
        assert!(glyph16(0x22, 0x2F).is_none());
        assert!(glyph16(0x74, 0x25).is_none());
    }

    #[test]
    fn caption_symbols_are_only_at_93_88_to_91() {
        for c in 0x21..=0x7E {
            assert_eq!(caption_symbol(0x7D, c).is_some(), (0x78..=0x7B).contains(&c), "{c:x}");
        }
        assert!(caption_symbol(0x7C, 0x78).is_none());
        // 3 本線の 2 つは左右対称
        let (a, b) = (caption_symbol(0x7D, 0x78).unwrap(), caption_symbol(0x7D, 0x79).unwrap());
        assert_eq!(a.map(u16::reverse_bits), b);
    }
}
