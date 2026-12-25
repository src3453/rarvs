//! DV の可変長符号と、1 セグメント (5 マクロブロック) のビット列の詰め込み・復号。
//!
//! 誤りを見逃したときの絵はここで決まる。壊れたバイトの先は符号の区切りがずれて読まれ、
//! ゼロの連続や大きな振幅のエスケープ符号に化けると、正しい絵の上に高い周波数の縞や市松が
//! 1 成分だけ大きく乗る。溢れた符号は他のブロックの空きに置かれているので、壊れたブロックの
//! 終わりがずれると、同じマクロブロックやセグメントの無傷のブロックの高域まで化ける。

use std::sync::OnceLock;

/// ブロックの先頭の固定部分 (DC 9 bit + DCT モード 1 bit + クラス 2 bit)
pub const HEAD_BITS: usize = 12;
/// マクロブロックの先頭 (誤り状態 4 bit + QNO 4 bit)
pub const MB_HEAD_BITS: usize = 8;
/// ブロックの終わり (EOB) を表す連続数
const RUN_EOB: u8 = 127;

/// 短い符号の (長さ, その長さの符号の (ゼロの連続数, 振幅))。符号は表の順に小さい値から割り当てる。
/// 長さに符号ビット (振幅が 0 でないときに付く) は含まない。この後に 13 bit のゼロの連続 (0..63) と
/// 15 bit の振幅 (0..255) が続き、すべてのビット列がどれかの符号になる
const SHORT: &[(u8, &[(u8, u8)])] = &[
    (2, &[(0, 1)]),
    (3, &[(0, 2)]),
    (4, &[(RUN_EOB, 0), (1, 1), (0, 3), (0, 4)]),
    (5, &[(2, 1), (1, 2), (0, 5), (0, 6)]),
    (6, &[(3, 1), (4, 1), (0, 7), (0, 8)]),
    (7, &[(5, 1), (6, 1), (2, 2), (1, 3), (1, 4), (0, 9), (0, 10), (0, 11)]),
    (
        8,
        &[
            (7, 1), (8, 1), (9, 1), (10, 1), (3, 2), (4, 2), (2, 3), (1, 5),
            (1, 6), (1, 7), (0, 12), (0, 13), (0, 14), (0, 15), (0, 16), (0, 17),
        ],
    ),
    (
        9,
        &[
            (11, 1), (12, 1), (13, 1), (14, 1), (5, 2), (6, 2), (3, 3), (4, 3),
            (2, 4), (2, 5), (1, 8), (0, 18), (0, 19), (0, 20), (0, 21), (0, 22),
        ],
    ),
    (10, &[(5, 3), (3, 4), (3, 5), (2, 6), (1, 9), (1, 10), (1, 11)]),
    (11, &[(0, 0), (1, 0), (6, 3), (4, 4), (3, 6), (1, 12), (1, 13), (1, 14)]),
    (
        12,
        &[
            (2, 0), (3, 0), (4, 0), (5, 0), (7, 2), (8, 2), (9, 2), (10, 2), (7, 3), (8, 3),
            (4, 5), (3, 7), (2, 7), (2, 8), (2, 9), (2, 10), (2, 11), (1, 15), (1, 16), (1, 17),
        ],
    ),
];
const RUN_BITS: u8 = 13;
const AMP_BITS: u8 = 15;
const MAX_BITS: usize = 15;

#[derive(Clone, Copy, Default)]
struct Entry {
    run: u8,
    amp: u8,
    /// 符号ビットを除く長さ
    len: u8,
}

struct Tables {
    /// 先頭 15 bit → 符号
    decode: Vec<Entry>,
    /// 連続数 << 8 | 振幅 → (符号, 長さ)。符号ビットを除く。長さ 0 は直接の符号がない
    encode: Vec<(u32, u8)>,
    /// 連続数 << 8 | 振幅 → 符号ビットと、連続だけの符号を足した全体の長さ
    len: Vec<u8>,
    eob: (u32, u8),
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut decode = vec![Entry::default(); 1 << MAX_BITS];
        let mut encode = vec![(0u32, 0u8); 64 << 8];
        let mut eob = (0, 0);
        // 次に割り当てる符号 (15 bit に左詰め)
        let mut next = 0usize;
        let mut add = |run: u8, amp: u8, len: u8| {
            let span = 1usize << (MAX_BITS - len as usize);
            decode[next..next + span].fill(Entry { run, amp, len });
            let code = ((next / span) as u32, len);
            if run == RUN_EOB {
                eob = code;
            } else {
                let e = &mut encode[(run as usize) << 8 | amp as usize];
                // 同じ意味の短い符号があればそちらを使う
                if e.1 == 0 {
                    *e = code;
                }
            }
            next += span;
        };
        for &(len, codes) in SHORT {
            codes.iter().for_each(|&(run, amp)| add(run, amp, len));
        }
        (0..64).for_each(|run| add(run, 0, RUN_BITS));
        (0..=255).for_each(|amp| add(0, amp, AMP_BITS));
        assert_eq!(next, 1 << MAX_BITS, "DV VLC table must be complete");

        let mut len = vec![0u8; 64 << 8];
        for run in 0..64 {
            for amp in 1..256 {
                let direct = encode[run << 8 | amp].1;
                len[run << 8 | amp] =
                    1 + if direct > 0 { direct } else { encode[(run - 1) << 8].1 + encode[amp].1 };
            }
        }
        Tables { decode, encode, len, eob }
    })
}

/// (ゼロの連続数, 振幅 1..255) の符号の長さ [bit] (符号ビット込み)
#[inline]
pub fn vlc_len(run: u32, amp: u32) -> u32 {
    tables().len[(run << 8 | amp) as usize] as u32
}

fn put(out: &mut Vec<u8>, v: u32, n: u8) {
    out.extend((0..n).rev().map(|i| (v >> i & 1) as u8));
}

/// 符号化・復号する 1 ブロック。`levels` はジグザグ順の量子化値 (0 番目は DC)
#[derive(Clone, Debug, PartialEq)]
pub struct RawBlock {
    pub levels: [f32; 64],
    pub m248: bool,
    pub class: usize,
}

/// 1 ブロックの符号列 (1 要素 1 bit。ヘッダと EOB を含む)
fn block_bits(b: &RawBlock) -> Vec<u8> {
    let t = tables();
    let mut out = Vec::with_capacity(256);
    put(&mut out, b.levels[0] as i32 as u32 & 0x1ff, 9);
    put(&mut out, b.m248 as u32, 1);
    put(&mut out, b.class as u32, 2);
    let mut run = 0usize;
    for &l in &b.levels[1..] {
        if l == 0.0 {
            run += 1;
            continue;
        }
        let amp = l.abs() as usize;
        let mut code = t.encode[run << 8 | amp];
        if code.1 == 0 {
            let zeros = t.encode[(run - 1) << 8];
            put(&mut out, zeros.0, zeros.1);
            code = t.encode[amp];
        }
        put(&mut out, code.0, code.1);
        out.push((l < 0.0) as u8);
        run = 0;
    }
    put(&mut out, t.eob.0, t.eob.1);
    out
}

/// マクロブロック内のブロックの領域 [bit] (輝度 4 + 色差 2) から、各ブロックの先頭の位置と全体の長さを求める
fn offsets<const B: usize>(areas: &[usize; B]) -> ([usize; B], usize) {
    let mut pos = MB_HEAD_BITS;
    let starts = std::array::from_fn(|i| {
        let s = pos;
        pos += areas[i];
        s
    });
    (starts, pos)
}

/// セグメントのブロックを詰める。自分の領域 → マクロブロック内の空き → セグメント内の空き の順で、
/// 入りきらない分は捨てる。戻り値はマクロブロックごとのビット列 (1 要素 1 bit)
pub fn pack<const B: usize>(blocks: &[RawBlock], qno: usize, areas: &[usize; B]) -> Vec<Vec<u8>> {
    let (starts, total) = offsets(areas);
    let bits: Vec<Vec<u8>> = blocks.iter().map(block_bits).collect();
    let mut taken = vec![0usize; blocks.len()];
    // 空きは 0 で埋める
    let mut mbs = vec![vec![0u8; total]; blocks.len() / B];
    let mut seg_free = Vec::new();
    for (m, mb) in mbs.iter_mut().enumerate() {
        mb[4..MB_HEAD_BITS].copy_from_slice(&std::array::from_fn::<u8, 4, _>(|i| (qno >> (3 - i) & 1) as u8));
        let mut free = Vec::new();
        for i in 0..B {
            let src = &bits[m * B + i];
            let n = src.len().min(areas[i]);
            mb[starts[i]..starts[i] + n].copy_from_slice(&src[..n]);
            taken[m * B + i] = n;
            free.extend(starts[i] + n..starts[i] + areas[i]);
        }
        let mut free = free.into_iter();
        for i in m * B..(m + 1) * B {
            let rest = &bits[i][taken[i]..];
            for (&b, at) in rest.iter().zip(free.by_ref().take(rest.len())) {
                mb[at] = b;
                taken[i] += 1;
            }
        }
        seg_free.extend(free.map(|at| (m, at)));
    }
    let mut free = seg_free.into_iter();
    for (src, n) in bits.iter().zip(&taken) {
        let rest = &src[*n..];
        for (&b, (m, at)) in rest.iter().zip(free.by_ref().take(rest.len())) {
            mbs[m][at] = b;
        }
    }
    mbs
}

/// 復号の途中のブロック
struct Reader {
    block: RawBlock,
    pos: usize,
    done: bool,
    /// 途中で切れた符号
    carry: Vec<u8>,
}

impl Reader {
    fn new(area: &[u8]) -> Self {
        let v = |r: std::ops::Range<usize>| area[r].iter().fold(0i32, |a, &b| a << 1 | b as i32);
        let dc = v(0..9);
        let mut levels = [0f32; 64];
        levels[0] = if dc >= 256 { dc - 512 } else { dc } as f32;
        let block = RawBlock { levels, m248: area[9] != 0, class: v(10..12) as usize };
        Self { block, pos: 0, done: false, carry: Vec::new() }
    }

    /// 続きのビットを読み、使わずに残したビットを返す
    fn feed<'a>(&mut self, bits: &'a [u8]) -> &'a [u8] {
        if self.done {
            return bits;
        }
        let decode = &tables().decode;
        let mut buf = std::mem::take(&mut self.carry);
        buf.extend_from_slice(bits);
        let mut at = 0;
        loop {
            let avail = buf.len() - at;
            let key = (0..MAX_BITS).fold(0, |a, i| a << 1 | *buf.get(at + i).unwrap_or(&0) as usize);
            let e = decode[key];
            let len = e.len as usize + (e.amp != 0) as usize;
            if len > avail {
                self.carry = buf.split_off(at);
                return &[];
            }
            at += len;
            if e.run != RUN_EOB {
                self.pos += e.run as usize + 1;
            }
            // 化けた符号で 64 個を超えたらそこで打ち切る
            if e.run == RUN_EOB || self.pos >= 64 {
                self.done = true;
                return &bits[bits.len() - (buf.len() - at)..];
            }
            let amp = e.amp as f32;
            self.block.levels[self.pos] = if e.amp != 0 && buf[at - 1] != 0 { -amp } else { amp };
        }
    }
}

/// `pack` の逆。戻り値は (マクロブロックごとの QNO, ブロック)
pub fn unpack<const B: usize>(mbs: &[Vec<u8>], areas: &[usize; B]) -> (Vec<usize>, Vec<RawBlock>) {
    let (starts, _) = offsets(areas);
    let mut readers = Vec::with_capacity(mbs.len() * B);
    let mut seg_pool = Vec::new();
    let mut qnos = Vec::with_capacity(mbs.len());
    for mb in mbs {
        qnos.push(mb[4..MB_HEAD_BITS].iter().fold(0, |a, &b| a << 1 | b as usize));
        let first = readers.len();
        let mut pool = Vec::new();
        for i in 0..B {
            let area = &mb[starts[i]..starts[i] + areas[i]];
            let mut r = Reader::new(area);
            pool.extend_from_slice(r.feed(&area[HEAD_BITS..]));
            readers.push(r);
        }
        let mut rest = &pool[..];
        for r in &mut readers[first..] {
            rest = r.feed(rest);
        }
        seg_pool.extend_from_slice(rest);
    }
    let mut rest = &seg_pool[..];
    for r in &mut readers {
        rest = r.feed(rest);
    }
    (qnos, readers.into_iter().map(|r| r.block).collect())
}
