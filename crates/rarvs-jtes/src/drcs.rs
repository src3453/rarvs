//! 外字 (DRCS・DJCS) のデータユニットと字形 (告示 別表第二十五号、別表第二十号 別記第7)。
//!
//! ```text
//! 1 バイト DRCS (03/0): 送出モード、論理画素構成、集合 04/1〜04/15、先頭の符号、パターンデータ …
//! 2 バイト DRCS (03/1): 送出モード、論理画素構成、先頭の符号 (第 1・第 2 バイト)、パターンデータ …
//! DJCS          (03/2): 送出モード、論理画素構成、{符号 (第 1・第 2 バイト)、パターンデータ} …
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

/// データユニットパラメタ (別表第十一号 別記第2)
pub const UNIT_DRCS1: u8 = 0x30;
pub const UNIT_DRCS2: u8 = 0x31;
pub const UNIT_DJCS: u8 = 0x32;

/// 外字 1 字の字形
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// 論理画素の横と縦の数
    w: usize,
    h: usize,
    /// 左から右、上から下の順。各バイトは b8 が先 (別表第二十五号 2(5))。行の境でもビットは詰めたまま
    bits: Vec<u8>,
}

impl Pattern {
    fn dot(&self, x: f32, y: f32) -> bool {
        if x < 0.0 || y < 0.0 || x >= self.w as f32 || y >= self.h as f32 {
            return false;
        }
        let k = y as usize * self.w + x as usize;
        self.bits[k / 8] >> (7 - k % 8) & 1 == 1
    }

    /// 大きさ `cell` (横, 縦) [1/256] の表示区画の中の位置 (u, v) (0〜1) が前景か
    pub fn covers(&self, cell: (i32, i32), u: f32, v: f32) -> bool {
        let (x, y) = (u * cell.0 as f32, v * cell.1 as f32);
        // 特殊サイズ 1 (16 × 20) の字は、デザイン枠を別記第4 (1) の図の位置に置く: (拡大率, 区画の左上からのずれ)。
        // 例: 縦倍の枠は上 9・下 3 を空けた 36。枠は 2 ライン目からなので、字形の左上は 9 − 2 = 7
        let place = match cell {
            _ if (self.w, self.h) != (16, 20) => None,
            (16, 24) => Some((1.0, 1.0, 0.0, 2.0)),
            (16, 48) => Some((1.0, 2.0, 0.0, 7.0)),
            (32, 24) => Some((2.0, 1.0, 0.0, 2.0)),
            (32, 48) => Some((2.0, 2.0, 0.0, 7.0)),
            (20, 20) => Some((1.0, 1.0, 2.0, 0.0)),
            _ => None,
        };
        match place {
            Some((sx, sy, x0, y0)) => self.dot((x - x0) / sx, (y - y0) / sy),
            // 自分の大きさの区画では 1 画素ずつ対応する。別表第十五号で使えない組み合わせは区画いっぱいに伸ばす
            None => self.dot(u * self.w as f32, v * self.h as f32),
        }
    }
}

/// 論理画素構成 (別表第二十五号 別記第2) の (横, 縦)。横書小形は手元の HTML で「07／r」だが、
/// 07/8 と 07/10 の間なので 07/9 と読む
fn logical_size(code: u8) -> Option<(usize, usize)> {
    Some(match code {
        0x73 => (16, 24),
        0x78 => (8, 24),
        0x79 => (8, 12),
        0x7A => (24, 20),
        0x7B => (24, 12),
        0x62 => (12, 12),
        0x6B => (16, 20),
        0x64 => (20, 20),
        0x7C => (6, 10),
        _ => return None,
    })
}

/// 表の中で DJCS に使う集合の番号 (DRCS-0〜15 の次)
const DJCS: u8 = 16;

/// 受信機が持つ外字の表
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// (集合の番号、第 1 バイト、第 2 バイト)。1 バイトの集合は第 1 バイトを 0 とする
    patterns: BTreeMap<(u8, u8, u8), Arc<Pattern>>,
}

impl Table {
    /// DRCS-1〜15 の字
    pub fn one_byte(&self, set: u8, code: u8) -> Option<&Arc<Pattern>> {
        self.patterns.get(&(set, 0, code))
    }

    /// DRCS-0 の字
    pub fn two_byte(&self, b1: u8, b2: u8) -> Option<&Arc<Pattern>> {
        self.patterns.get(&(0, b1, b2))
    }

    /// DJCS の字 (漢字系集合の 48〜84 区)
    pub fn djcs(&self, b1: u8, b2: u8) -> Option<&Arc<Pattern>> {
        self.patterns.get(&(DJCS, b1, b2))
    }

    /// 外字のデータユニット 1 つを取り込む。ほかの種別は無視する
    pub fn load(&mut self, unit: u8, data: &[u8]) {
        let [mode, size, rest @ ..] = data else { return };
        // 送出モード (2(2)): b8〜b5 が 0 = 圧縮しない 2 色。その他は未定義
        if !matches!(unit, UNIT_DRCS1..=UNIT_DJCS) || mode >> 4 != 0 {
            return;
        }
        let set = match (unit, rest.first()) {
            (UNIT_DRCS1, Some(&s @ 0x41..=0x4F)) => s & 15,
            (UNIT_DRCS1, _) => return,
            (UNIT_DRCS2, _) => 0,
            _ => DJCS,
        };
        // b1 = すべての外字符号集合を消す、b2 = このデータユニットの外字の集合だけを消す
        if mode & 1 == 1 {
            self.patterns.clear();
        } else if mode & 2 == 2 {
            self.patterns.retain(|k, _| k.0 != set);
        }
        let Some((w, h)) = logical_size(*size) else { return };
        let bytes = (w * h).div_ceil(8);
        let valid = 0x21..=0x7E;
        let mut put = |key: (u8, u8, u8), bits: &[u8]| {
            self.patterns.insert(key, Arc::new(Pattern { w, h, bits: bits.to_vec() }));
        };
        if unit == UNIT_DJCS {
            // 別記第7 の図: 1 字ごとに外字符号が付く
            for d in rest.chunks_exact(2 + bytes) {
                if (0x50..=0x74).contains(&d[0]) && valid.contains(&d[1]) {
                    put((set, d[0], d[1]), &d[2..]);
                }
            }
            return;
        }
        let [b1, b2, patterns @ ..] = rest else { return };
        let (mut b1, mut b2) = (if unit == UNIT_DRCS1 { 0 } else { *b1 }, *b2);
        for bits in patterns.chunks_exact(bytes) {
            if !valid.contains(&b2) || (unit == UNIT_DRCS2 && !valid.contains(&b1)) {
                break;
            }
            put((set, b1, b2), bits);
            // 続く字の符号は 1 ずつ増える (2(4))。2 バイトの集合は 94 × 94 の表なので、94 点の次は次の区の 1 点とする
            b2 += 1;
            if unit == UNIT_DRCS2 && b2 > 0x7E {
                (b1, b2) = (b1 + 1, 0x21);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (x, y) だけが前景の字形
    fn dot(w: usize, h: usize, x: usize, y: usize) -> Vec<u8> {
        let mut b = vec![0; (w * h).div_ceil(8)];
        let k = y * w + x;
        b[k / 8] |= 0x80 >> (k % 8);
        b
    }

    /// 区画の中で前景になる点 [1/256]
    fn on(p: &Pattern, cell: (i32, i32)) -> Vec<(i32, i32)> {
        let at = |x: i32, y: i32| p.covers(cell, (x as f32 + 0.5) / cell.0 as f32, (y as f32 + 0.5) / cell.1 as f32);
        (0..cell.1).flat_map(|y| (0..cell.0).map(move |x| (x, y))).filter(|&(x, y)| at(x, y)).collect()
    }

    #[test]
    fn logical_sizes_and_bit_order() {
        // 別表第二十五号 別記第2 の伝送バイト数
        for (code, bytes) in [(0x73, 48), (0x78, 24), (0x79, 12), (0x7A, 60), (0x7B, 36), (0x62, 18), (0x6B, 40), (0x64, 50), (0x7C, 8)] {
            let (w, h) = logical_size(code).unwrap();
            assert_eq!((w * h).div_ceil(8), bytes);
            // 2(5) と別記第3 の図: 左から右、上から下に b8 から詰める。横が 8 の倍数でなくても行の境で詰め直さない
            let mut t = Table::default();
            t.load(UNIT_DRCS1, &[&[0, code, 0x41, 0x21], &dot(w, h, w - 1, 1)[..]].concat());
            assert_eq!(on(t.one_byte(1, 0x21).unwrap(), (w as i32, h as i32)), [(w as i32 - 1, 1)]);
        }
        // 別記第3 (8) の図: 特殊サイズ 2 の 2 ライン目は PD(3) の b4 から始まる
        let mut t = Table::default();
        let mut bits = [0; 50];
        bits[2] = 0x08;
        t.load(UNIT_DRCS1, &[&[0, 0x64, 0x41, 0x21], &bits[..]].concat());
        assert_eq!(on(t.one_byte(1, 0x21).unwrap(), (20, 20)), [(0, 1)]);
    }

    #[test]
    fn special_1_design_frame() {
        // 別表第二十五号 別記第4 (1): デザイン枠 (15 × 18) の左上の角の画素が、大きさごとの枠の左上に来る。
        // 別記第3 (7) の図で、枠は 2 ライン目の b7 から始まる
        let mut t = Table::default();
        t.load(UNIT_DRCS1, &[&[0, 0x6B, 0x41, 0x21], &dot(16, 20, 1, 1)[..], &dot(16, 20, 15, 18)].concat());
        for (cell, first, last) in [
            ((16, 24), (1, 3), (15, 20)),
            ((16, 48), (1, 9), (15, 44)),
            ((32, 24), (2, 3), (31, 20)),
            ((32, 48), (2, 9), (31, 44)),
            ((16, 20), (1, 1), (15, 18)),
            ((20, 20), (3, 1), (17, 18)),
        ] {
            assert_eq!(on(t.one_byte(1, 0x21).unwrap(), cell)[0], first, "{cell:?}");
            assert_eq!(*on(t.one_byte(1, 0x22).unwrap(), cell).last().unwrap(), last, "{cell:?}");
        }
    }

    #[test]
    fn codes_and_clearing() {
        let glyphs = |n: usize| vec![0xFF; 12 * n];
        let mut t = Table::default();
        // 2(4): 続く字の符号は 1 ずつ増える。2 つの集合にわたらないので、7/14 の次は捨てる
        t.load(UNIT_DRCS1, &[&[0, 0x79, 0x4F, 0x7D], &glyphs(3)[..]].concat());
        assert!(t.one_byte(15, 0x7D).is_some() && t.one_byte(15, 0x7E).is_some());
        assert_eq!(t.patterns.len(), 2);
        t.load(UNIT_DRCS2, &[&[0, 0x79, 0x21, 0x7E], &glyphs(2)[..]].concat());
        assert!(t.two_byte(0x21, 0x7E).is_some() && t.two_byte(0x22, 0x21).is_some());
        // 2(2): b2 = その集合だけを消す
        t.load(UNIT_DRCS1, &[&[2, 0x79, 0x4F, 0x21], &glyphs(1)[..]].concat());
        assert!(t.one_byte(15, 0x7D).is_none() && t.one_byte(15, 0x21).is_some() && t.two_byte(0x21, 0x7E).is_some());
        // b8〜b5 が 0 でない送出モードは未定義なので、何もしない
        let before = t.clone();
        t.load(UNIT_DRCS1, &[&[0x11, 0x79, 0x41, 0x21], &glyphs(1)[..]].concat());
        assert_eq!(t, before);
        // b1 = すべてを消す
        t.load(UNIT_DRCS1, &[&[1, 0x79, 0x41, 0x21], &glyphs(1)[..]].concat());
        assert_eq!(t.patterns.len(), 1);
        // 途中で切れたデータは、揃っている字だけを取る
        t.load(UNIT_DRCS1, &[&[1, 0x79, 0x41, 0x21], &glyphs(2)[..20]].concat());
        assert_eq!(t.patterns.len(), 1);
        for short in [&[][..], &[1], &[0, 0x79], &[0, 0x79, 0x41]] {
            t.load(UNIT_DRCS1, short);
        }
    }

    #[test]
    fn djcs_has_a_code_before_each_pattern() {
        // 別表第二十号 別記第7 の図: PB7・PB8 が第 1 字の符号、PB49・PB50 が第 2 字の符号
        let mut t = Table::default();
        let one = |b1: u8, b2: u8| [&[b1, b2][..], &[0xFF; 40]].concat();
        t.load(UNIT_DJCS, &[&[1, 0x6B][..], &one(0x50, 0x21), &one(0x74, 0x24)].concat());
        assert!(t.djcs(0x50, 0x21).is_some() && t.djcs(0x74, 0x24).is_some());
        assert_eq!(t.patterns.len(), 2);
    }
}
