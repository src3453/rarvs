//! オシロスコープ用に、最近のフィールドの信号 (コンポジットと、受像機の中の Y・C・Pb・Pr) を持っておき、
//! 選んだラインだけを返す。
//!
//! エンジンはオシロスコープが開いている間だけ、毎フィールド [`ScopeRing::push`] する。フロントエンドは
//! 表示の更新ごとに [`ScopeRing::extract`] で前回より新しいフィールドを全部受け取り、残光に積み重ねる。

use std::collections::VecDeque;
use std::sync::Arc;
use rarvs_composite::decoder::ReceiverSignals;
use rarvs_composite::frame::Field;

/// 持っておくフィールド数 (表示の更新が遅いときに間のフィールドを取りこぼさないため)
pub const RING_FIELDS: usize = 16;

/// [`extract`] で選ぶ信号のビット
pub const COMPOSITE: u32 = 1;
pub const Y: u32 = 2;
pub const C: u32 = 4;
pub const PB: u32 = 8;
pub const PR: u32 = 16;
const CHANNELS: [u32; 5] = [COMPOSITE, Y, C, PB, PR];

/// `Shared::scope_active` のうち、受像機の中の信号も要ることを表すビット
pub const WANT_RECEIVER: u32 = 4;

/// 1 フィールドぶんの信号 (S 映像なら Y + C を足したもの、コンポーネントなら Y)
pub struct ScopeField {
    pub id: u64,
    pub pal: bool,
    pub parity: u8,
    pub line_samples: usize,
    pub raster_lines: usize,
    /// バッファ先頭のライン番号 (1 始まり)
    pub first_line: usize,
    pub frame_total_lines: usize,
    /// バッファのうちこのフィールドだけのライン数 (次のフィールドのバッファの先頭と重ならない部分)。
    /// 続けて並べると切れ目のない信号になる
    pub own_lines: usize,
    /// 垂直同期の始まるライン番号 [第 1, 第 2 フィールド]
    pub vsync_line: [f32; 2],
    pub fs: f32,
    pub data: Arc<Vec<f32>>,
    /// 受像機の中の信号 (要るときだけ)
    pub receiver: Option<ReceiverSignals>,
}

impl ScopeField {
    pub fn from_field(id: u64, field: &Field) -> Self {
        let s = field.std;
        let data = if field.separate && !field.component {
            field
                .data
                .iter()
                .zip(&field.chroma)
                .map(|(y, c)| y + c)
                .collect()
        } else {
            field.data.clone()
        };
        let p = field.parity as usize & 1;
        let fl = s.raster_first_line;
        let own_lines = (fl[1 - p] + s.frame_total_lines - fl[p]) % s.frame_total_lines;
        Self {
            id,
            pal: s.is_pal(),
            parity: field.parity,
            line_samples: s.line_samples,
            raster_lines: s.raster_lines,
            first_line: s.raster_first_line[field.parity as usize & 1],
            frame_total_lines: s.frame_total_lines,
            own_lines: own_lines.min(s.raster_lines),
            vsync_line: s.vsync_line,
            fs: s.fs,
            data: Arc::new(data),
            receiver: None,
        }
    }

    pub fn with_receiver(mut self, signals: Option<ReceiverSignals>) -> Self {
        self.receiver = signals;
        self
    }

    /// 信号 1 種類ぶんのバッファ (このフィールドになければ None)
    fn channel(&self, bit: u32) -> Option<&[f32]> {
        let r = self.receiver.as_ref();
        match bit {
            COMPOSITE => Some(&self.data),
            Y => r.map(|r| &r.y[..]),
            C => r.and_then(|r| r.c.as_deref()),
            PB => r.map(|r| &r.pb[..]),
            PR => r.map(|r| &r.pr[..]),
            _ => None,
        }
    }

    /// ライン番号 n がバッファの何ライン目か (このフィールドのバッファになければ None)
    fn line_index(&self, n: usize) -> Option<usize> {
        let t = self.frame_total_lines;
        let i = (n + t - self.first_line % t) % t;
        (i < self.raster_lines).then_some(i)
    }
}

#[derive(Default)]
pub struct ScopeRing {
    fields: VecDeque<Arc<ScopeField>>,
}

impl ScopeRing {
    pub fn push(&mut self, f: ScopeField) {
        self.fields.push_back(Arc::new(f));
        while self.fields.len() > RING_FIELDS {
            self.fields.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.fields.clear();
    }

    /// `after` より新しいフィールド (新しい方から最大 `max_fields`、古い順に並べる)
    /// 持っているいちばん新しい番号が `after` より小さければ番号が振り直された (エンジンの作り直し) ので、最初から返す。
    pub fn newer(&self, after: u64, max_fields: usize) -> Vec<Arc<ScopeField>> {
        let newest = self.fields.back().map_or(0, |f| f.id);
        let after = if newest < after { 0 } else { after };
        let mut v: Vec<_> = self
            .fields
            .iter()
            .rev()
            .filter(|f| f.id > after)
            .take(max_fields.max(1))
            .cloned()
            .collect();
        v.reverse();
        v
    }
}

/// フィールドの列から、ライン番号 `line` から `count` ライン (フレームの終わりで折り返す) のうち
/// 各フィールドにあるものを、`channels` (ビットの和) の信号について取り出す。リトルエンディアン:
/// ```text
/// 件数: u32
/// フィールドごと: id: u64, pal: u32, parity: u32, line_samples: u32, fs: f32, ライン数 n: u32,
///                 入っている信号: u32, 続いて n 回 (ライン番号: u32, 信号ごと (ビットの小さい順) に f32 × line_samples)
/// ```
/// 選んだ信号のうちフィールドにないもの (コンポーネント接続の C など) は「入っている信号」から外れる
pub fn extract(fields: &[Arc<ScopeField>], channels: u32, line: usize, count: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    for f in fields {
        let t = f.frame_total_lines;
        let ls = f.line_samples;
        let bufs: Vec<(u32, &[f32])> =
            CHANNELS.iter().filter(|&&b| channels & b != 0).filter_map(|&b| Some((b, f.channel(b)?))).collect();
        // 受像機の信号はバッファの末尾 (次のフィールドと重なるライン) を持たない
        let lines = bufs.iter().map(|(_, d)| d.len() / ls).min().unwrap_or(0);
        let wanted: Vec<(usize, usize)> = (0..count.min(t))
            .filter_map(|k| {
                let n = (line.max(1) - 1 + k) % t + 1;
                f.line_index(n).filter(|&i| i < lines).map(|i| (n, i))
            })
            .collect();
        out.extend_from_slice(&f.id.to_le_bytes());
        for v in [f.pal as u32, f.parity as u32, f.line_samples as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&f.fs.to_le_bytes());
        out.extend_from_slice(&(wanted.len() as u32).to_le_bytes());
        out.extend_from_slice(&bufs.iter().fold(0, |m, (b, _)| m | b).to_le_bytes());
        for (n, i) in wanted {
            out.extend_from_slice(&(n as u32).to_le_bytes());
            for (_, d) in &bufs {
                out.extend(d[i * ls..(i + 1) * ls].iter().flat_map(|v| v.to_le_bytes()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_requested_lines_per_field() {
        let s = &rarvs_ntsc::timing::NTSC;
        let mut ring = ScopeRing::default();
        for i in 0..20u64 {
            let mut f = Field::new(s);
            f.set_index(i);
            // バッファ先頭 (第 1 フィールドはライン 10、第 2 はライン 272) に目印
            f.data[0] = i as f32;
            ring.push(ScopeField::from_field(i + 1, &f));
        }
        assert_eq!(ring.newer(0, 100).len(), RING_FIELDS);
        let got = ring.newer(18, 8);
        assert_eq!(got.iter().map(|f| f.id).collect::<Vec<_>>(), vec![19, 20]);

        // ライン 10 から 3 ライン: 第 1 フィールド (id 19, index 18) は 3 ライン、第 2 フィールドにはない
        let out = extract(&got, COMPOSITE, 10, 3);
        let u32_at = |o: usize| u32::from_le_bytes(out[o..o + 4].try_into().unwrap());
        assert_eq!(u32_at(0), 2);
        assert_eq!(u64::from_le_bytes(out[4..12].try_into().unwrap()), 19);
        assert_eq!(u32_at(20), 910);
        assert_eq!(u32_at(28), 3);
        assert_eq!(u32_at(32), COMPOSITE);
        assert_eq!(u32_at(36), 10);
        assert_eq!(f32::from_le_bytes(out[40..44].try_into().unwrap()), 18.0);
        let second = 4 + 32 + 3 * (4 + 910 * 4);
        assert_eq!(u32_at(second + 24), 0);
        assert_eq!(out.len(), second + 32);
    }

    #[test]
    fn line_lookup_wraps_into_next_frame() {
        let s = &rarvs_ntsc::timing::NTSC;
        let mut f = Field::new(s);
        f.set_index(1); // 第 2 フィールド: ライン 272〜525、続いて次のフレームの 1〜9
        let sf = ScopeField::from_field(1, &f);
        assert!(sf.line_index(272).is_some() && sf.line_index(525).is_some() && sf.line_index(9).is_some());
        assert!(sf.line_index(10).is_none() && sf.line_index(271).is_none());
    }

    #[test]
    fn extracts_receiver_signals_and_drops_missing_ones() {
        let s = &rarvs_ntsc::timing::NTSC;
        let mut f = Field::new(s);
        f.set_index(0);
        let len = s.stream_lines(0) * s.line_samples;
        let sig = |c| ReceiverSignals { lines: s.stream_lines(0), y: vec![1.0; len], c, pb: vec![3.0; len], pr: vec![4.0; len] };
        let head = |r: Option<ReceiverSignals>| {
            let out = extract(&[Arc::new(ScopeField::from_field(1, &f).with_receiver(r))], Y | C | PR, 30, 1);
            let at = |o: usize| u32::from_le_bytes(out[o..o + 4].try_into().unwrap());
            // (ライン数, 入っている信号, 信号ごとの先頭の値)
            let n = (out.len() - 36) / (4 * s.line_samples);
            let first: Vec<f32> = (0..n).map(|k| f32::from_bits(at(40 + k * 4 * s.line_samples))).collect();
            (at(28), at(32), first)
        };
        assert_eq!(head(Some(sig(Some(vec![2.0; len])))), (1, Y | C | PR, vec![1.0, 2.0, 4.0]));
        assert_eq!(head(Some(sig(None))), (1, Y | PR, vec![1.0, 4.0]));
        assert_eq!(head(None), (0, 0, vec![]));
    }
}
