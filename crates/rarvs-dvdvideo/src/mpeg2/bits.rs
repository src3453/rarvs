//! ビット読み書きとスタートコード探索。

pub struct BitWriter {
    pub buf: Vec<u8>,
    cur: u32,
    n: u32,
}

impl BitWriter {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            cur: 0,
            n: 0,
        }
    }

    #[inline]
    pub fn put(&mut self, bits: u32, value: u32) {
        debug_assert!(bits <= 32);
        if bits == 0 {
            return;
        }
        let v = value & (u32::MAX >> (32 - bits));
        self.cur = (self.cur << bits) | v;
        self.n += bits;
        while self.n >= 8 {
            let shift = self.n - 8;
            self.buf.push((self.cur >> shift) as u8);
            self.n -= 8;
            self.cur &= (1u32 << self.n) - 1;
        }
    }

    pub fn bit_pos(&self) -> usize {
        self.buf.len() * 8 + self.n as usize
    }

    /// 0 でバイト境界まで埋める。
    pub fn align(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put(pad, 0);
        }
    }

    pub fn start_code(&mut self, code: u8) {
        self.align();
        self.buf.extend_from_slice(&[0, 0, 1, code]);
    }

    pub fn into_bytes(mut self) -> Vec<u8> {
        self.align();
        self.buf
    }
}

impl Default for BitWriter {
    fn default() -> Self {
        Self::new()
    }
}

pub struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    pub fn with_bit(data: &'a [u8], bit: usize) -> Self {
        Self { data, bit }
    }

    pub fn bit_pos(&self) -> usize {
        self.bit
    }

    pub fn bits_left(&self) -> usize {
        self.data.len() * 8 - self.bit
    }

    #[inline]
    pub fn bit(&mut self) -> Option<u32> {
        if self.bit >= self.data.len() * 8 {
            return None;
        }
        let byte = self.data[self.bit >> 3];
        let v = (byte >> (7 - (self.bit & 7))) & 1;
        self.bit += 1;
        Some(v as u32)
    }

    /// `n` bit (最大 32) を読む。
    pub fn bits(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        if self.bits_left() < n as usize {
            self.bit = self.data.len() * 8;
            return None;
        }
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }

    pub fn skip(&mut self, n: u32) {
        self.bit = (self.bit + n as usize).min(self.data.len() * 8);
    }

    /// 次の `n` bit を読まずに見る。
    pub fn peek(&self, n: u32) -> Option<u32> {
        let mut r = Self::with_bit(self.data, self.bit);
        r.bits(n)
    }

    /// 符号付きの `n` bit を読む (2 の補数)。
    pub fn sbits(&mut self, n: u32) -> Option<i32> {
        let v = self.bits(n)? as i32;
        let half = 1i32 << (n - 1);
        Some(if v & half != 0 { v - (1 << n) } else { v })
    }
}

/// `00 00 01 xx` のスタートコードを列挙する。
pub fn find_start_codes(data: &[u8]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            out.push((i, data[i + 3]));
            i += 4;
        } else {
            i += 1;
        }
    }
    out
}

/// 位置 `from` 以降で次に現れるスタートコードの位置 (見つからなければ `data.len()`)。
pub fn next_start_code(data: &[u8], from: usize) -> usize {
    let mut i = from;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            return i;
        }
        i += 1;
    }
    data.len()
}
