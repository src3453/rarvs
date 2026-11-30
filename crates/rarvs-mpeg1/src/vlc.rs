//! MPEG-1 の VLC。
//!
//! DCT 係数の (run, level) 表だけが MPEG-1 固有。それ以外は
//! `rarvs-mpeg2::vlc` の実装を使う (両規格で同じ表)。

use super::tables::{RL_BITS, RL_CODE, RL_LEVEL, RL_RUN};
use rarvs_mpeg2::bits::{BitReader, BitWriter};
use std::collections::HashMap;
use std::sync::LazyLock;

pub use rarvs_mpeg2::vlc::{
    BType, PType, read_addr_code, read_btype, read_cbp, read_dc_diff, read_itype, read_motion,
    read_ptype, write_addr_incr, write_btype, write_cbp, write_dc_diff, write_itype, write_motion,
    write_ptype,
};

/// DCT 係数の復号結果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rl {
    Level { run: u32, level: i32 },
    Escape,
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
        let i = *self.map.get(peek)?;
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

/// エスケープ符号 (MPEG-1: run 6 bit + level 8 bit、必要なら追加 8 bit)。
pub fn write_escape(bw: &mut BitWriter, run: u32, level: i32) {
    bw.put(6, 1);
    bw.put(6, run);
    if level.unsigned_abs() < 128 {
        bw.put(8, (level & 0xFF) as u32);
    } else if level >= 128 {
        bw.put(16, level as u32 & 0xFFFF);
    } else {
        bw.put(16, (0x8000 | ((level + 256) & 0xFF)) as u32);
    }
}

pub fn read_escape_level(br: &mut BitReader) -> Option<i32> {
    let b = br.bits(8)? as i32;
    if b == 0x80 {
        Some(br.bits(8)? as i32 - 256)
    } else if b == 0 {
        Some(br.bits(8)? as i32)
    } else if b >= 0x80 {
        Some(b - 256)
    } else {
        Some(b)
    }
}

pub fn write_rl(bw: &mut BitWriter, run: u32, level: i32) {
    debug_assert!(run < 64);
    let a = level.unsigned_abs();
    if a <= 255
        && let Some(&i) = RL_INDEX.get(&((run << 8) | a))
    {
        bw.put(RL_BITS[i] as u32, RL_CODE[i] as u32);
        bw.put(1, (level < 0) as u32);
        return;
    }
    write_escape(bw, run, level);
}

pub fn write_eob(bw: &mut BitWriter) {
    bw.put(2, 2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rl_roundtrip() {
        for (run, level) in [(0u32, 1i32), (0, 40), (1, 18), (31, 1), (16, 2), (5, 3)] {
            let mut bw = BitWriter::new();
            write_rl(&mut bw, run, level);
            write_eob(&mut bw);
            let data = bw.into_bytes();
            let mut br = BitReader::new(&data);
            match read_rl(&mut br).unwrap() {
                Rl::Level { run: r, level: l } => assert_eq!((r, l), (run, level)),
                other => panic!("{other:?}"),
            }
            assert_eq!(read_rl(&mut br), Some(Rl::Eob));
        }
    }
}
