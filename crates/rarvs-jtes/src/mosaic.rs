//! モザイク集合 A〜D の形 (告示 別表第二十号 別記第5 の図から起こしたもの)。
//!
//! 図は表示区画を横 2 × 縦 3 の升に分けた枠の上に描かれている。ここでは枠の角・辺の中点・区画の中心を結ぶ
//! 図形とみなし、表示区画の中の位置 (左上が (0, 0)、右下が (1, 1)) が前景かどうかを返す。
//!
//! 図が印刷の走査画像なので、線の太さと間隔は図から測った値を画素に合わせて丸めた (「読み取り」と書いた定数)。

/// モザイク集合。指示の終端符号 03/2〜03/5 の順
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MosaicSet {
    A,
    B,
    /// 分離した升 (ノンスペーシング)
    C,
    /// 三角形 (ノンスペーシング)
    D,
}

impl MosaicSet {
    /// 指示の終端符号 (03/2〜03/5、別記第8 の注 1 の F5〜F8)
    pub fn from_final(f: u8) -> Option<Self> {
        Some(match f {
            0x32 => MosaicSet::A,
            0x33 => MosaicSet::B,
            0x34 => MosaicSet::C,
            0x35 => MosaicSet::D,
            _ => return None,
        })
    }

    /// 動作位置を進めず、後続の文字と合成する集合か (別表第二十号 1(3))
    pub fn non_spacing(self) -> bool {
        matches!(self, MosaicSet::C | MosaicSet::D)
    }

    /// 図に形のある符号か (空欄と網かけの欄は未定義)
    pub fn is_defined(self, code: u8) -> bool {
        let (col, row) = (code >> 4, code & 15);
        // 2/0 と 7/15 は SP と DEL の位置で、4 枚とも網かけ
        if !(0x21..=0x7E).contains(&code) {
            return false;
        }
        match self {
            MosaicSet::A => true,
            MosaicSet::B => matches!(col, 2 | 3) || (matches!(col, 6 | 7) && row <= 13),
            MosaicSet::C => matches!(col, 2 | 3 | 6 | 7) || code == 0x5F,
            MosaicSet::D => matches!(col, 3..=6),
        }
    }
}

/// 弧の半径 (読み取り)。区画の幅・高さのどちらに対しても 1/4
const ARC_RADIUS: f32 = 0.25;
/// 弧と縦線の太さ (読み取り)。区画の幅の 1/16 = 標準の大きさで 1 画素
const LINE: f32 = 1.0 / 16.0;

/// 表示区画の中の位置 (x, y) が前景か。未定義の符号は常に背景
pub fn covers(set: MosaicSet, code: u8, x: f32, y: f32) -> bool {
    if !set.is_defined(code) || !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
        return false;
    }
    let (col, row) = (code >> 4, code & 15);
    // 枠の升を単位にした座標: 横 0〜2、縦 0〜3
    let p = (x * 2.0, y * 3.0);
    match (set, col) {
        (MosaicSet::A, 4 | 5) => a_middle(col, row, x, y),
        (MosaicSet::A, _) => sextant(code, p),
        (MosaicSet::B, 2 | 3) => b_left(col, row, x, y),
        // B の 6・7 列は A の 4・5 列の前景と背景を入れ替えたもの
        (MosaicSet::B, _) => corner(col == 7, row, p),
        (MosaicSet::C, _) => sextant(code, p) && separated(x, y),
        (MosaicSet::D, _) => d_triangle(col, row, p),
    }
}

/// モザイクの分離化 (別記第11 STL): 区画を横 1/2・縦 1/3 の小素片に分け、それぞれの周辺部に間隔を設ける。
/// (x, y) が小素片の内側に残る位置なら true。
///
/// 間隔の幅は告示の文にないので、分離した升の形であるモザイク集合 C の図から測った
/// (左右は升の幅の 1/8、上下は升の高さの 1/4 = 標準の大きさで 1 画素と 2 画素)
pub fn separated(x: f32, y: f32) -> bool {
    let (fx, fy) = ((x * 2.0).fract(), (y * 3.0).fract());
    (0.125..0.875).contains(&fx) && (0.25..0.75).contains(&fy)
}

/// 2 × 3 の升: b1 左上、b2 右上、b3 左中、b4 右中、b5 左下、**b7** 右下。5/15 はすべての升
fn sextant(code: u8, (x, y): (f32, f32)) -> bool {
    const BIT: [u8; 6] = [0, 1, 2, 3, 4, 6];
    code == 0x5F || code >> BIT[(y as usize).min(2) * 2 + (x as usize).min(1)] & 1 == 1
}

/// 多角形の内側か (偶奇規則)
fn inside(poly: &[(f32, f32)], (x, y): (f32, f32)) -> bool {
    let mut odd = false;
    for (i, &(x1, y1)) in poly.iter().enumerate() {
        let (x2, y2) = poly[(i + 1) % poly.len()];
        if (y1 > y) != (y2 > y) && x < x1 + (y - y1) * (x2 - x1) / (y2 - y1) {
            odd = !odd;
        }
    }
    odd
}

/// 集合 A の 4・5 列
fn a_middle(col: u8, row: u8, x: f32, y: f32) -> bool {
    match (col, row) {
        // 左端・右端に沿う縦線。図の線は上下の端の手前で途切れて見えるが、走査のかすれとみて区画の高さいっぱいに引く
        (4, 14) => (LINE..2.0 * LINE).contains(&x),
        (5, 14) => (LINE..2.0 * LINE).contains(&(1.0 - x)),
        // 横 4 × 縦 6 の市松。左上が前景
        (4, 15) => ((x * 4.0) as u32 + (y * 6.0) as u32).is_multiple_of(2),
        (5, 15) => true,
        _ => !corner(col == 5, row, (x * 2.0, y * 3.0)),
    }
}

/// 集合 B の 6・7 列 (0〜13 行)。7 列は 6 列の左右を入れ替えたもの (13 行だけは上下)
fn corner(right: bool, row: u8, (x, y): (f32, f32)) -> bool {
    if row == 13 {
        // 上 (6 列)・下 (7 列) の辺から中心へ向かう三角形
        return inside(&[(0.0, 0.0), (2.0, 0.0), (1.0, 1.5)], (x, if right { 3.0 - y } else { y }));
    }
    let p = (if right { 2.0 - x } else { x }, y);
    // 左下の隅 (0〜5 行、隅を除いた側が前景) と、左上の隅 (6〜11 行、隅が前景)
    match row {
        0 => !inside(&[(0.0, 2.0), (1.0, 3.0), (0.0, 3.0)], p),
        1 => !inside(&[(0.0, 2.0), (2.0, 3.0), (0.0, 3.0)], p),
        2 => !inside(&[(0.0, 1.0), (1.0, 3.0), (0.0, 3.0)], p),
        3 => !inside(&[(0.0, 1.0), (2.0, 3.0), (0.0, 3.0)], p),
        4 => !inside(&[(0.0, 0.0), (1.0, 3.0), (0.0, 3.0)], p),
        5 => !inside(&[(0.0, 0.0), (2.0, 3.0), (0.0, 3.0)], p),
        6 => inside(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)], p),
        7 => inside(&[(0.0, 0.0), (2.0, 0.0), (0.0, 1.0)], p),
        8 => inside(&[(0.0, 0.0), (1.0, 0.0), (0.0, 2.0)], p),
        9 => inside(&[(0.0, 0.0), (2.0, 0.0), (0.0, 2.0)], p),
        10 => inside(&[(0.0, 0.0), (1.0, 0.0), (0.0, 3.0)], p),
        11 => inside(&[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 2.0)], p),
        // 左右の辺から中心へ向かう三角形
        12 => inside(&[(0.0, 0.0), (1.0, 1.5), (0.0, 3.0)], p),
        _ => false,
    }
}

/// 集合 B の 2・3 列
fn b_left(col: u8, row: u8, x: f32, y: f32) -> bool {
    let left = col == 2;
    // 左右を入れ替えた対が多いので、3 列は折り返してから比べる
    let mx = if left { x } else { 1.0 - x };
    let my = if left { y } else { 1.0 - y };
    let within = |v: f32, a: f32, b: f32| (a..b).contains(&v);
    // 左の辺の中央を中心とする円までの距離
    let r = mx.hypot(y - 0.5);
    match row {
        // 2/0 は未定義、3/0 は下半分
        0 => y >= 0.5,
        1 => mx < 0.5 && y >= 0.5,
        // 中央の升。3/2 は横に広い
        2 => within(y, 1.0 / 3.0, 2.0 / 3.0) && if left { within(x, 1.0 / 3.0, 2.0 / 3.0) } else { within(x, 1.0 / 6.0, 5.0 / 6.0) },
        // 中央の縦帯の下半分 (2/3)、上半分 (3/3)
        3 => within(x, 1.0 / 3.0, 2.0 / 3.0) && (y >= 0.5) == left,
        // 左上 (2/4)・右上 (3/4) の 1/4 を除いた形
        4 => mx >= 0.5 || y >= 0.5,
        // 左下・右下の隅を除いた形
        5 => mx + 0.5 >= y,
        // 上辺と、向かいの辺の中央を結ぶ三角形
        6 => y < mx / 2.0,
        // 縦の辺全体から、向かいの辺の中央へ向かう三角形
        7 => mx / 2.0 <= y && y < 1.0 - mx / 2.0,
        8 => y >= 0.5 + mx / 2.0,
        // 五角形: 2/9 は下向き、3/9 は上向き
        9 => my < 1.0 - (x - 0.5).abs(),
        10 => !within(y, 0.5 - mx / 2.0, 0.5 + mx / 2.0),
        // 上の 2 隅 (2/11)、下の 2 隅 (3/11)
        11 => my < (x - 0.5).abs(),
        // 砂時計: 2/12 は左右、3/12 は上下
        12 => ((x - 0.5).abs() >= (y - 0.5).abs()) == left,
        // 半円: 13 弧の線、14 塗りつぶし、15 半円を除いた形
        13 => within(r, ARC_RADIUS - LINE, ARC_RADIUS),
        14 => r < ARC_RADIUS,
        15 => r >= ARC_RADIUS,
        _ => false,
    }
}

/// 集合 D: 直角の頂点が左上 (3 列)・右下 (4 列)・左下 (5 列)・右上 (6 列) にある三角形。行が置く範囲を決める
fn d_triangle(col: u8, row: u8, (x, y): (f32, f32)) -> bool {
    // (左, 上, 幅, 高さ) [升]
    let (x0, y0, w, h) = match row {
        0..=5 => ((row / 3) as f32, (row % 3) as f32, 1.0, 1.0),
        6 | 7 => ((row - 6) as f32, 0.0, 1.0, 3.0),
        8..=10 => (0.0, (row - 8) as f32, 2.0, 1.0),
        11 | 12 => ((row - 11) as f32, 0.0, 1.0, 2.0),
        13 | 14 => ((row - 13) as f32, 1.0, 1.0, 2.0),
        _ => (0.0, 0.0, 2.0, 3.0),
    };
    let (u, v) = ((x - x0) / w, (y - y0) / h);
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return false;
    }
    match col {
        3 => u + v < 1.0,
        4 => u + v >= 1.0,
        5 => u < v,
        _ => u >= v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 横 2 × 縦 3 の升の中心が前景かを b1 b2 b3 b4 b5 b7 の順のビットにする
    fn cells(set: MosaicSet, code: u8) -> u8 {
        (0..6).fold(0, |a, k| a | (covers(set, code, 0.25 + 0.5 * (k % 2) as f32, (0.5 + (k / 2) as f32) / 3.0) as u8) << k)
    }

    fn area(set: MosaicSet, code: u8) -> f32 {
        let n = 96;
        let hit = (0..n * n).filter(|i| covers(set, code, ((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32)).count();
        hit as f32 / (n * n) as f32
    }

    #[test]
    fn sextants_use_b7_for_the_bottom_right() {
        // 別記第5 (1)(3) の図: 2・3 列は右下の升がなく、6・7 列は右下の升がある
        for set in [MosaicSet::A, MosaicSet::C] {
            for (code, want) in [
                (0x21, 0b000001),
                (0x22, 0b000010),
                (0x24, 0b000100),
                (0x28, 0b001000),
                (0x2F, 0b001111),
                (0x30, 0b010000),
                (0x3F, 0b011111),
                (0x60, 0b100000),
                (0x70, 0b110000),
                (0x7E, 0b111110),
                (0x5F, 0b111111),
            ] {
                assert_eq!(cells(set, code), want, "{set:?} {code:02x}");
            }
        }
    }

    #[test]
    fn undefined_codes_draw_nothing() {
        // 別記第5 の図の空欄と網かけ
        let undefined = |s: MosaicSet| (0x20..=0x7F).filter(|&c| !s.is_defined(c)).collect::<Vec<u8>>();
        assert_eq!(undefined(MosaicSet::A), [0x20, 0x7F]);
        let b: Vec<u8> = [0x20].into_iter().chain(0x40..=0x5F).chain([0x6E, 0x6F, 0x7E, 0x7F]).collect();
        assert_eq!(undefined(MosaicSet::B), b);
        let c: Vec<u8> = [0x20].into_iter().chain(0x40..=0x5E).chain([0x7F]).collect();
        assert_eq!(undefined(MosaicSet::C), c);
        let d: Vec<u8> = (0x20..=0x2F).chain(0x70..=0x7F).collect();
        assert_eq!(undefined(MosaicSet::D), d);
        for s in [MosaicSet::A, MosaicSet::B, MosaicSet::C, MosaicSet::D] {
            for c in undefined(s) {
                assert_eq!(area(s, c), 0.0, "{s:?} {c:02x}");
            }
            // 図に形のある符号は必ず何かを描く
            for c in (0x20..=0x7F).filter(|&c| s.is_defined(c)) {
                assert!(area(s, c) > 0.02, "{s:?} {c:02x}");
            }
        }
    }

    #[test]
    fn slanted_shapes_follow_the_figure() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.02;
        // (1) 4/0: 左下の升の半分。4/5: 対角線の下半分。4/12: 左の三角を除いた形
        for (code, want) in [(0x40, 1.0 / 12.0), (0x45, 0.5), (0x46, 11.0 / 12.0), (0x4C, 0.75), (0x4F, 0.5), (0x5B, 0.5)] {
            assert!(near(area(MosaicSet::A, code), want), "A {code:02x} {}", area(MosaicSet::A, code));
        }
        // (2) 6・7 列は (1) の 4・5 列の前景と背景を入れ替えた形
        for row in 0..14 {
            for col in [4, 5] {
                let (a, b) = (area(MosaicSet::A, col << 4 | row), area(MosaicSet::B, (col + 2) << 4 | row));
                assert!(near(a + b, 1.0), "{col}/{row}: {a} {b}");
            }
        }
        // (2) 2・3 列: 半円は半径 1/4
        let half = std::f32::consts::PI / 32.0;
        for (code, want) in [(0x21, 0.25), (0x30, 0.5), (0x22, 1.0 / 9.0), (0x32, 2.0 / 9.0), (0x24, 0.75), (0x25, 0.875), (0x27, 0.5), (0x29, 0.75), (0x2B, 0.25), (0x3C, 0.5), (0x2E, half), (0x3F, 1.0 - half)] {
            assert!(near(area(MosaicSet::B, code), want), "B {code:02x} {}", area(MosaicSet::B, code));
        }
        // (4) 3/0: 左上の升の左上半分。6/7: 右の列いっぱいの、直角が右上の三角
        assert!(covers(MosaicSet::D, 0x30, 0.05, 0.05) && !covers(MosaicSet::D, 0x30, 0.45, 0.3));
        assert!(covers(MosaicSet::D, 0x67, 0.95, 0.05) && !covers(MosaicSet::D, 0x67, 0.55, 0.95));
        assert!(near(area(MosaicSet::D, 0x3B), 1.0 / 6.0));
        // 直角の向きが違う 4 つの全面の三角は、対角の 2 つで全面になる
        for (a, b) in [(0x3F, 0x4F), (0x5F, 0x6F)] {
            assert!(near(area(MosaicSet::D, a) + area(MosaicSet::D, b), 1.0));
        }
    }

    #[test]
    fn set_c_is_separated() {
        // 別記第5 (3) の図: 升の周りに間隔がある。別記第11 STL の分離化と同じ間隔を使う
        assert!(near_quarter(area(MosaicSet::C, 0x5F)));
        assert!(!covers(MosaicSet::C, 0x5F, 0.01, 0.17) && covers(MosaicSet::C, 0x5F, 0.25, 1.0 / 6.0));
        fn near_quarter(a: f32) -> bool {
            (a - 0.375).abs() < 0.02
        }
    }
}
