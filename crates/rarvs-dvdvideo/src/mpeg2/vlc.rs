//! VLC の読み書き。

use super::bits::{BitReader, BitWriter};
use super::tables::*;
use std::collections::HashMap;
use std::sync::LazyLock;

/// DCT 係数の (run, level) を表す復号結果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rl {
    /// run 個のゼロのあとに level (符号込み)
    Level { run: u32, level: i32 },
    /// エスケープ (呼び出し側が run 6 bit + level 12 bit を読む)
    Escape,
    /// ブロック終端
    Eob,
}

struct DecoderTable {
    max: u32,
    map: Vec<i16>,
    lens: Vec<u8>,
}

impl DecoderTable {
    fn new(entries: &[(u16, u8)], max: u32) -> Self {
        let mut map = vec![-1i16; 1usize << max];
        let mut lens = Vec::with_capacity(entries.len());
        for (i, &(code, len)) in entries.iter().enumerate() {
            lens.push(len);
            let shift = max - len as u32;
            let start = (code as usize) << shift;
            let n = 1usize << shift;
            for slot in &mut map[start..start + n] {
                *slot = i as i16;
            }
        }
        Self { max, map, lens }
    }

    fn read(&self, br: &mut BitReader) -> Option<usize> {
        let left = br.bits_left();
        if left == 0 {
            return None;
        }
        let take = self.max.min(left as u32);
        let peek = (br.peek(take)? as usize) << (self.max - take);
        let i = self.map[peek];
        if i < 0 {
            return None;
        }
        let i = i as usize;
        let len = self.lens[i] as u32;
        if len > left as u32 {
            return None;
        }
        br.skip(len);
        Some(i)
    }
}

static RL_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| {
    let entries: Vec<(u16, u8)> = (0..113).map(|i| (RL_CODE[i], RL_BITS[i])).collect();
    DecoderTable::new(&entries, 16)
});

static DC_LUM: LazyLock<DecoderTable> = LazyLock::new(|| {
    let e: Vec<(u16, u8)> = (0..12).map(|i| (DC_LUM_CODE[i], DC_LUM_BITS[i])).collect();
    DecoderTable::new(&e, 9)
});

static DC_CHR: LazyLock<DecoderTable> = LazyLock::new(|| {
    let e: Vec<(u16, u8)> = (0..12)
        .map(|i| (DC_CHROMA_CODE[i], DC_CHROMA_BITS[i]))
        .collect();
    DecoderTable::new(&e, 10)
});

static PAT_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MB_PAT, 9));
static ADDR_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MB_ADDR, 11));
static MOTION_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MOTION, 10));
static PTYPE_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MB_PTYPE, 6));
static BTYPE_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MB_BTYPE, 6));
static ITYPE_TABLE: LazyLock<DecoderTable> = LazyLock::new(|| DecoderTable::new(&MB_ITYPE, 2));

static RL_INDEX: LazyLock<HashMap<u32, usize>> = LazyLock::new(|| {
    let mut m = HashMap::with_capacity(111);
    for i in 0..111 {
        m.insert(((RL_RUN[i] as u32) << 8) | RL_LEVEL[i] as u32, i);
    }
    m
});

pub fn read_rl(br: &mut BitReader) -> Option<Rl> {
    let i = RL_TABLE.read(br)?;
    match i {
        111 => Some(Rl::Escape),
        112 => Some(Rl::Eob),
        _ => {
            let sign = br.bit()?;
            let level = RL_LEVEL[i] as i32;
            Some(Rl::Level {
                run: RL_RUN[i] as u32,
                level: if sign == 1 { -level } else { level },
            })
        }
    }
}

pub fn write_rl(bw: &mut BitWriter, run: u32, level: i32) {
    debug_assert!(run < 64);
    let a = level.unsigned_abs();
    if a <= 255 {
        if let Some(&i) = RL_INDEX.get(&((run << 8) | a)) {
            bw.put(RL_BITS[i] as u32, RL_CODE[i] as u32);
            bw.put(1, (level < 0) as u32);
            return;
        }
    }
    // escape: 6 bit のエスケープ符号、run (6 bit)、level (12 bit 符号付き)
    bw.put(6, 1);
    bw.put(6, run);
    bw.put(12, (level & 0xFFF) as u32);
}

pub fn write_eob(bw: &mut BitWriter) {
    bw.put(2, 2);
}

pub fn read_dc_diff(br: &mut BitReader, chroma: bool) -> Option<i32> {
    let size = (if chroma { &*DC_CHR } else { &*DC_LUM }).read(br)? as u32;
    if size == 0 {
        return Some(0);
    }
    let v = br.bits(size)? as i32;
    Some(if v < (1 << (size - 1)) {
        v - ((1 << size) - 1)
    } else {
        v
    })
}

pub fn write_dc_diff(bw: &mut BitWriter, diff: i32, chroma: bool) {
    if diff == 0 {
        let (code, bits) = if chroma {
            (DC_CHROMA_CODE[0], DC_CHROMA_BITS[0])
        } else {
            (DC_LUM_CODE[0], DC_LUM_BITS[0])
        };
        bw.put(bits as u32, code as u32);
        return;
    }
    let ad = diff.unsigned_abs() as u32;
    let index = 31 - (2 * ad).leading_zeros();
    let (code, bits) = if chroma {
        (
            DC_CHROMA_CODE[index as usize],
            DC_CHROMA_BITS[index as usize],
        )
    } else {
        (DC_LUM_CODE[index as usize], DC_LUM_BITS[index as usize])
    };
    bw.put(bits as u32, code as u32);
    let v = if diff < 0 {
        (diff - 1) as u32
    } else {
        diff as u32
    };
    bw.put(index, v & ((1u32 << index) - 1));
}

/// 1 つの macroblock_address_increment 符号 (エスケープは 33) を読む。
pub fn read_addr_code(br: &mut BitReader) -> Option<usize> {
    ADDR_TABLE.read(br)
}

pub fn write_addr_incr(bw: &mut BitWriter, incr: u32) {
    debug_assert!(incr >= 1);
    let mut run = incr - 1;
    while run >= 33 {
        bw.put(11, 0x008);
        run -= 33;
    }
    let (code, bits) = MB_ADDR[run as usize];
    bw.put(bits as u32, code as u32);
}

pub fn read_cbp(br: &mut BitReader) -> Option<u32> {
    PAT_TABLE.read(br).map(|v| v as u32)
}

pub fn write_cbp(bw: &mut BitWriter, cbp: u32) {
    let (code, bits) = MB_PAT[cbp as usize];
    bw.put(bits as u32, code as u32);
}

/// 動きベクトルの 1 成分。`predictor` は前のマクロブロックの値 (half-pel 単位)。
pub fn read_motion(br: &mut BitReader, f_code: u32, predictor: i32) -> Option<i32> {
    let i = MOTION_TABLE.read(br)?;
    if i == 0 {
        return Some(predictor);
    }
    let sign = br.bit()?;
    let shift = f_code - 1;
    let mut r = if shift > 0 {
        let residual = br.bits(shift)?;
        (((i as i32) - 1) << shift | residual as i32) + 1
    } else {
        i as i32
    };
    if sign == 1 {
        r = -r;
    }
    Some(predictor + r)
}

pub fn write_motion(bw: &mut BitWriter, diff: i32, f_code: u32) {
    if diff == 0 {
        bw.put(1, 1);
        return;
    }
    let sign = (diff < 0) as u32;
    let val = diff.unsigned_abs() - 1;
    let bit_size = f_code - 1;
    let code = (val >> bit_size) as usize + 1;
    if code > 16 {
        // 範囲外は 0 に丸める (エンコーダ側でクリップしておく)
        bw.put(1, 1);
        return;
    }
    bw.put(MOTION[code].1 as u32, MOTION[code].0 as u32);
    bw.put(1, sign);
    if bit_size > 0 {
        bw.put(bit_size, val & ((1 << bit_size) - 1));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PType {
    Intra,
    Pattern,
    Motion,
    MotionPattern,
    QuantIntra,
    QuantPattern,
    QuantMotionPattern,
}

impl PType {
    pub fn intra(self) -> bool {
        matches!(self, PType::Intra | PType::QuantIntra)
    }

    pub fn quant(self) -> bool {
        matches!(
            self,
            PType::QuantIntra | PType::QuantPattern | PType::QuantMotionPattern
        )
    }

    pub fn pattern(self) -> bool {
        matches!(
            self,
            PType::Pattern | PType::MotionPattern | PType::QuantPattern | PType::QuantMotionPattern
        )
    }

    pub fn motion(self) -> bool {
        matches!(
            self,
            PType::Motion | PType::MotionPattern | PType::QuantMotionPattern
        )
    }
}

pub fn read_ptype(br: &mut BitReader) -> Option<PType> {
    Some(match PTYPE_TABLE.read(br)? {
        0 => PType::Intra,
        1 => PType::Pattern,
        2 => PType::Motion,
        3 => PType::MotionPattern,
        4 => PType::QuantIntra,
        5 => PType::QuantPattern,
        _ => PType::QuantMotionPattern,
    })
}

pub fn write_ptype(bw: &mut BitWriter, t: PType) {
    let i = match t {
        PType::Intra => 0,
        PType::Pattern => 1,
        PType::Motion => 2,
        PType::MotionPattern => 3,
        PType::QuantIntra => 4,
        PType::QuantPattern => 5,
        PType::QuantMotionPattern => 6,
    };
    let (code, bits) = MB_PTYPE[i];
    bw.put(bits as u32, code as u32);
}

/// B ピクチャの macroblock_type。[`read_btype`] の結果。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BType {
    pub intra: bool,
    pub forward: bool,
    pub backward: bool,
    pub pattern: bool,
    pub quant: bool,
}

pub fn read_btype(br: &mut BitReader) -> Option<BType> {
    let mut t = BType::default();
    match BTYPE_TABLE.read(br)? {
        0 => t.intra = true,
        1 => t.backward = true,
        2 => {
            t.backward = true;
            t.pattern = true;
        }
        3 => t.forward = true,
        4 => {
            t.forward = true;
            t.pattern = true;
        }
        5 => {
            t.forward = true;
            t.backward = true;
        }
        6 => {
            t.forward = true;
            t.backward = true;
            t.pattern = true;
        }
        7 => {
            t.intra = true;
            t.quant = true;
        }
        8 => {
            t.backward = true;
            t.pattern = true;
            t.quant = true;
        }
        9 => {
            t.forward = true;
            t.pattern = true;
            t.quant = true;
        }
        _ => {
            t.forward = true;
            t.backward = true;
            t.pattern = true;
            t.quant = true;
        }
    }
    Some(t)
}

pub fn write_btype(bw: &mut BitWriter, t: BType) {
    let i = match (t.intra, t.quant, t.forward, t.backward, t.pattern) {
        (true, false, _, _, _) => 0,
        (false, false, false, true, false) => 1,
        (false, false, false, true, true) => 2,
        (false, false, true, false, false) => 3,
        (false, false, true, false, true) => 4,
        (false, false, true, true, false) => 5,
        (false, false, true, true, true) => 6,
        (true, true, _, _, _) => 7,
        (false, true, false, true, _) => 8,
        (false, true, true, false, _) => 9,
        _ => 10,
    };
    let (code, bits) = MB_BTYPE[i];
    bw.put(bits as u32, code as u32);
}

/// I ピクチャの macroblock_type。返り値は quant を伴うか。
pub fn read_itype(br: &mut BitReader) -> Option<bool> {
    Some(ITYPE_TABLE.read(br)? == 1)
}

pub fn write_itype(bw: &mut BitWriter, quant: bool) {
    let (code, bits) = MB_ITYPE[quant as usize];
    bw.put(bits as u32, code as u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip_rl(run: u32, level: i32) {
        let mut bw = BitWriter::new();
        write_rl(&mut bw, run, level);
        let data = bw.into_bytes();
        let mut br = BitReader::new(&data);
        let got = read_rl(&mut br);
        assert_eq!(
            got,
            Some(Rl::Level { run, level }),
            "run={run} level={level}"
        );
    }

    #[test]
    fn rl_table_roundtrip() {
        for i in 0..111 {
            let run = RL_RUN[i] as u32;
            let level = RL_LEVEL[i] as i32;
            roundtrip_rl(run, level);
            roundtrip_rl(run, -level);
        }
        for (run, level) in [(0, 50), (0, -50), (10, 100), (10, -100), (0, 1000)] {
            let mut bw = BitWriter::new();
            write_rl(&mut bw, run, level);
            let data = bw.into_bytes();
            let mut br = BitReader::new(&data);
            assert_eq!(read_rl(&mut br).unwrap(), Rl::Escape);
            let r = br.bits(6).unwrap() + 1;
            let l = br.sbits(12).unwrap();
            assert_eq!((r as u32, l), (run + 1, level));
        }
    }

    #[test]
    fn dc_roundtrip() {
        for diff in -255..=255 {
            let mut bw = BitWriter::new();
            write_dc_diff(&mut bw, diff, false);
            let data = bw.into_bytes();
            let mut br = BitReader::new(&data);
            assert_eq!(
                read_dc_diff(&mut br, false).unwrap(),
                diff,
                "lum diff={diff}"
            );
            let mut bw = BitWriter::new();
            write_dc_diff(&mut bw, diff, true);
            let data = bw.into_bytes();
            let mut br = BitReader::new(&data);
            assert_eq!(
                read_dc_diff(&mut br, true).unwrap(),
                diff,
                "chroma diff={diff}"
            );
        }
    }

    #[test]
    fn motion_roundtrip() {
        for diff in -64..=64 {
            let mut bw = BitWriter::new();
            write_motion(&mut bw, diff, 3);
            let data = bw.into_bytes();
            let mut br = BitReader::new(&data);
            let got = read_motion(&mut br, 3, 0);
            assert_eq!(got, Some(diff), "mv diff={diff}");
        }
    }
}
