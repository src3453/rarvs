//! DAXI (Digital Auxiliary Information) コード。各フィールドの番号を入れた 77 ビットのデータ。
//!
//! 並びは、開始符号 13 (バーカー系列)・誤り検査 13・予備 27・フィールド番号 18・バンド番号 6。
//! 埋め込み副搬送波に同期した NRZ で、1 周期 = 1 ビット。1 = 100 IRE、0 = 0 IRE。
//! 1 ライン前は黒なので、くし形の差分からそのまま読める。
//!
//! 出典: US 4,309,721 (Christopher)、RCA Engineer 26-9 (1981) pp. 62–65。

use crate::format::buried_cycles_per_line;
use rarvs_core::timing::Standard;

pub const BITS: usize = 77;
const BARKER: u128 = 0b1_1111_0011_0101;
/// 生成多項式 x^13+x^12+x^11+x^10+x^7+x^6+x^5+x^4+x^2+1
const GENERATOR: u128 = 0b11_1100_1111_0101;
const LEVEL_IRE: f32 = 100.0;

/// 内周の終わりを示すバンド番号。
pub const END_BAND: u8 = 63;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Daxi {
    pub field: u32,
    pub band: u8,
}

fn remainder(mut v: u128) -> u128 {
    while v >> 13 != 0 {
        v ^= GENERATOR << (127 - v.leading_zeros() - 13);
    }
    v
}

impl Daxi {
    /// 77 ビットの符号 (最上位が先頭)。全体を生成多項式で割った余りが開始符号になるように検査ビットを選ぶ。
    pub fn code(self) -> u128 {
        let info = ((self.field & 0x3_FFFF) as u128) << 6 | (self.band & 63) as u128;
        let base = BARKER << 64 | info;
        // 検査ビットは x^51 の位置にあるので、x^-51 を掛ける代わりに 13 ビットを 1 つずつ合わせる
        let want = remainder(base) ^ BARKER;
        base | solve(want) << 51
    }

    pub fn from_code(code: u128) -> Option<Self> {
        (code >> 64 == BARKER && remainder(code) == BARKER)
            .then_some(Self { field: (code >> 6 & 0x3_FFFF) as u32, band: (code & 63) as u8 })
    }
}

/// `remainder(e << 51) == want` となる 13 ビットの `e` (GF(2) の連立方程式)。
fn solve(want: u128) -> u128 {
    let mut basis = [(0u128, 0u128); 13];
    for bit in 0..13 {
        let (mut v, mut e) = (remainder(1 << (51 + bit)), 1u128 << bit);
        while v != 0 {
            let top = (127 - v.leading_zeros()) as usize;
            if basis[top].0 == 0 {
                basis[top] = (v, e);
                break;
            }
            v ^= basis[top].0;
            e ^= basis[top].1;
        }
    }
    let (mut v, mut e) = (want, 0);
    while v != 0 {
        let top = (127 - v.leading_zeros()) as usize;
        v ^= basis[top].0;
        e ^= basis[top].1;
    }
    e
}

/// DAXI を載せるライン (フィールドバッファの番号)。525/60 は 17 と 280。
/// 625/50 の位置は文献で確かめられなかったので、同じ役割の 17 と 330 とする。
pub fn raster_line(s: &Standard, parity: u8) -> usize {
    let n = match (s.is_pal(), parity & 1) {
        (_, 0) => 17,
        (false, _) => 280,
        (true, _) => 330,
    };
    n - s.raster_first_line[parity as usize & 1]
}

fn bit_samples(s: &Standard) -> f64 {
    s.line_samples as f64 / buried_cycles_per_line(s)
}

/// 1 ラインに波形を書く。
pub fn write_line(s: &Standard, daxi: Daxi, line: &mut [f32]) {
    let (code, w, start) = (daxi.code(), bit_samples(s), s.active_start as f64);
    for (n, v) in line.iter_mut().enumerate().skip(s.active_start) {
        let k = ((n as f64 - start) / w) as usize;
        if k >= BITS {
            break;
        }
        *v = if code >> (BITS - 1 - k) & 1 == 1 { LEVEL_IRE } else { 0.0 };
    }
}

/// 再生した信号の、1 ライン前との差から読む。`shift` は水平同期の位置のずれ [サンプル]。
pub fn read_line(s: &Standard, line: &[f32], previous: &[f32], shift: f64) -> Option<Daxi> {
    let (w, start) = (bit_samples(s), s.active_start as f64 + shift);
    let mut code = 0u128;
    for k in 0..BITS {
        let mid = (start + (k as f64 + 0.5) * w) as isize;
        let sum: f32 = (mid - 2..=mid + 2)
            .filter_map(|n| Some(line.get(usize::try_from(n).ok()?)? - previous.get(n as usize)?))
            .sum();
        code = code << 1 | (sum > 5.0 * 0.5 * LEVEL_IRE) as u128;
    }
    Daxi::from_code(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, PAL};

    /// US 4,309,721 の例: フィールド 25,001・バンド 17 の検査ビットは 1000101101110
    #[test]
    fn matches_the_example_in_the_patent() {
        let code = Daxi { field: 25_001, band: 17 }.code();
        assert_eq!(code >> 51 & 0x1FFF, 0b1_0001_0110_1110);
        assert_eq!(Daxi::from_code(code), Some(Daxi { field: 25_001, band: 17 }));
    }

    #[test]
    fn detects_every_short_burst() {
        let code = Daxi { field: 200_123, band: 5 }.code();
        for len in 1..=13 {
            for at in 0..=(64 - len) {
                assert_eq!(Daxi::from_code(code ^ (((1u128 << len) - 1) << at)), None);
            }
        }
    }

    #[test]
    fn fits_in_the_active_part_of_a_line() {
        for s in [&NTSC, &PAL] {
            assert!(s.active_start as f64 + BITS as f64 * bit_samples(s) <= s.active_end() as f64);
            let mut line = vec![0.0; s.line_samples];
            let d = Daxi { field: 1234, band: 1 };
            write_line(s, d, &mut line);
            assert_eq!(read_line(s, &line, &vec![0.0; s.line_samples], 0.0), Some(d));
        }
    }
}
