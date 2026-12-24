//! 内蔵のドットフォントの原本 (`fonts/rarvs_osd.txt`)。
//!
//! 字とアイコンを、高さ 16 ドットの絵で置いたテキスト。`fonts/editor/` のエディタで直す。
//! アイコンは私用領域の字で、マークアップでは `{icon:名前}` と書く。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 1 字の行数と、そのうちベースラインより上の行数
pub const HEIGHT: usize = 16;
pub const ASCENT: usize = 14;
/// 半角の字の幅
pub const HALF: usize = 12;

#[derive(Debug, PartialEq)]
pub struct Glyph {
    /// 字間を含む幅 [ドット]。送りと同じ
    pub w: usize,
    /// w × [`HEIGHT`]。点いているドットは 1
    pub dots: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Font {
    pub glyphs: HashMap<char, Glyph>,
    icons: HashMap<String, char>,
}

/// 内蔵の原本
pub fn builtin() -> &'static Font {
    static FONT: OnceLock<Font> = OnceLock::new();
    FONT.get_or_init(|| parse(include_str!("../../fonts/rarvs_osd.txt")).expect("内蔵のドットフォント"))
}

/// 名前の付いたアイコンの字
pub fn icon(name: &str) -> Option<char> {
    builtin().icons.get(name).copied()
}

fn parse(text: &str) -> Result<Font, String> {
    let mut out = Font::default();
    let mut lines = text.lines().skip_while(|l| !l.starts_with("U+")).filter(|l| !l.is_empty());
    while let Some(head) = lines.next() {
        let bad = || format!("字を読めません: {head}");
        let (code, name) = head.strip_prefix("U+").and_then(|h| h.split_once(' ')).ok_or_else(bad)?;
        let ch = u32::from_str_radix(code, 16).ok().and_then(char::from_u32).ok_or_else(bad)?;
        let rows: Vec<&str> = lines.by_ref().take(HEIGHT).collect();
        let w = rows.first().map_or(0, |r| r.len());
        if rows.len() != HEIGHT || w == 0 || rows.iter().any(|r| r.len() != w || r.bytes().any(|b| b != b'.' && b != b'#')) {
            return Err(bad());
        }
        let dots = rows.iter().flat_map(|r| r.bytes().map(|b| (b == b'#') as u8)).collect();
        if out.glyphs.insert(ch, Glyph { w, dots }).is_some() {
            return Err(bad());
        }
        if ('\u{E000}'..='\u{F8FF}').contains(&ch) && out.icons.insert(name.to_string(), ch).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_source() {
        let g = &builtin().glyphs;
        // 半角カナは描いている途中なので、ここでは求めない
        assert!((' '..='~').chain("▶◀■●".chars()).all(|c| g[&c].w == HALF));
        assert!(parse("name: x\n\nU+0041 A\n#.\n").is_err());
        let icon = format!("U+E000 hi8\n{}", "#.#\n".repeat(HEIGHT));
        let font = parse(&icon).unwrap();
        assert_eq!((font.icons["hi8"], font.glyphs[&'\u{E000}'].w), ('\u{E000}', 3));
        assert!(parse(&format!("{icon}{}", icon.replace("E000", "E001"))).is_err());
    }
}
