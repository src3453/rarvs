//! MPEG-1 System (ISO/IEC 11172-1) のパック / PES 多重化と分離。
//!
//! Video CD は 2324 バイト (CD-ROM XA Mode 2 Form 2 のユーザーデータ) の
//! パックを 75/秒で並べる。ここではそのパックを実際の構文で組み立て、
//! 同じものを読み戻す。音声は透過 (呼び出し側が PES を渡す) で、
//! 符号化は行わない。

use rarvs_mpeg2::bits::BitWriter;

/// Video CD の 1 パック = 1 セクターのユーザーデータ。
pub const PACK_SIZE: usize = 2324;
/// Video CD の mux_rate (50 バイト/秒単位): 2324 * 75 / 50。
pub const MUX_RATE: u32 = 3486;
/// ビデオの PES ストリーム ID。
pub const VIDEO_ID: u8 = 0xE0;
/// 音声の PES ストリーム ID (最初の音声ストリーム)。
pub const AUDIO_ID: u8 = 0xC0;

const PACK_HEADER: usize = 12;
const SYSTEM_HEADER: usize = 15;

/// 多重化された 1 パケット。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub stream_id: u8,
    /// 90 kHz の PTS。
    pub pts: Option<u64>,
    /// 90 kHz の DTS (B フレームの並べ替えがあるとき)。
    pub dts: Option<u64>,
    pub data: Vec<u8>,
}

/// MPEG-1 System の多重化器。1 フレームぶんの ES をパック列にする。
pub struct Muxer {
    /// 最初のビデオパックに system header を入れたか。
    wrote_system_header: bool,
}

impl Muxer {
    pub fn new() -> Self {
        Self {
            wrote_system_header: false,
        }
    }

    pub fn reset(&mut self) {
        self.wrote_system_header = false;
    }

    /// ビデオ ES を 2324 バイトのパック列にする。PTS/DTS は最初のパケットだけに付く。
    /// B フレームを含むときは表示順の PTS と符号化順の DTS を渡す。
    pub fn mux_video(&mut self, pts: u64, dts: Option<u64>, es: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(es.len() + es.len() / 4 + PACK_SIZE);
        if !self.wrote_system_header {
            // VCD: 各ストリームの最初のパックは pack header + system header だけ。
            let mut pack = Vec::with_capacity(PACK_SIZE);
            put_pack_header(&mut pack, pts);
            put_system_header(&mut pack);
            pack.resize(PACK_SIZE, 0);
            out.extend_from_slice(&pack);
            self.wrote_system_header = true;
        }
        let scr = dts.unwrap_or(pts);
        let mut rest = es;
        let mut first = true;
        while !rest.is_empty() {
            let pts_len = if first {
                if dts.is_some() { 10 } else { 5 }
            } else {
                1
            };
            let max = PACK_SIZE - PACK_HEADER - 6 - pts_len;
            let take = rest.len().min(max);
            let (chunk, tail) = rest.split_at(take);
            let mut pack = Vec::with_capacity(PACK_SIZE);
            put_pack_header(&mut pack, scr);
            put_pes(
                &mut pack,
                VIDEO_ID,
                if first { Some(pts) } else { None },
                if first { dts } else { None },
                chunk,
            );
            pack.resize(PACK_SIZE, 0);
            out.extend_from_slice(&pack);
            rest = tail;
            first = false;
        }
        out
    }

    /// 音声 PES を 1 パックにする (符号化はしない。既に MPEG 音声フレームがある場合用)。
    pub fn mux_audio(&mut self, pts: u64, frame: &[u8]) -> Vec<u8> {
        let max = PACK_SIZE - PACK_HEADER - 6 - 5;
        let chunk = &frame[..frame.len().min(max)];
        let mut pack = Vec::with_capacity(PACK_SIZE);
        put_pack_header(&mut pack, pts);
        put_pes(&mut pack, AUDIO_ID, Some(pts), None, chunk);
        pack.resize(PACK_SIZE, 0);
        pack
    }
}

impl Default for Muxer {
    fn default() -> Self {
        Self::new()
    }
}

fn put_pack_header(out: &mut Vec<u8>, scr: u64) {
    let mut bw = BitWriter::new();
    bw.start_code(0xBA);
    bw.put(4, 2); // MPEG-1 pack header
    bw.put(3, ((scr >> 30) & 0x07) as u32);
    bw.put(1, 1);
    bw.put(15, ((scr >> 15) & 0x7FFF) as u32);
    bw.put(1, 1);
    bw.put(15, (scr & 0x7FFF) as u32);
    bw.put(1, 1);
    bw.put(1, 1); // marker before mux_rate
    bw.put(22, MUX_RATE);
    bw.put(1, 1);
    debug_assert_eq!(bw.bit_pos(), PACK_HEADER * 8);
    out.extend_from_slice(&bw.into_bytes());
}

fn put_system_header(out: &mut Vec<u8>) {
    let mut bw = BitWriter::new();
    bw.start_code(0xBB);
    let len_pos = bw.buf.len();
    bw.put(16, 0);
    bw.put(1, 1); // marker
    bw.put(22, MUX_RATE);
    bw.put(1, 1); // marker
    bw.put(6, 0); // audio_bound (VCD: video-only header)
    bw.put(1, 0); // fixed_flag
    bw.put(1, 1); // CSPS_flag
    bw.put(1, 1); // audio_lock_flag
    bw.put(1, 1); // video_lock_flag
    bw.put(1, 1); // marker
    bw.put(5, 1); // video_bound
    bw.put(8, 0xFF); // reserved
    // video stream bound: scale = 1024, buffer 46 KiB
    bw.put(8, 0xB9);
    bw.put(2, 3);
    bw.put(1, 1);
    bw.put(13, 46);
    let size = bw.buf.len();
    bw.buf[len_pos..len_pos + 2].copy_from_slice(&((size - 6) as u16).to_be_bytes());
    debug_assert_eq!(size, SYSTEM_HEADER);
    out.extend_from_slice(&bw.into_bytes());
}

fn put_pes(out: &mut Vec<u8>, stream_id: u8, pts: Option<u64>, dts: Option<u64>, payload: &[u8]) {
    let header = if dts.is_some() {
        10
    } else if pts.is_some() {
        5
    } else {
        1
    };
    let mut bw = BitWriter::new();
    bw.start_code(stream_id);
    bw.put(16, (payload.len() + header) as u32);
    match (pts, dts) {
        (Some(pts), Some(dts)) => {
            put_timestamp(&mut bw, 0x3, pts);
            put_timestamp(&mut bw, 0x1, dts);
        }
        (Some(pts), None) => put_timestamp(&mut bw, 0x2, pts),
        _ => bw.put(8, 0x0F),
    }
    bw.buf.extend_from_slice(payload);
    out.extend_from_slice(&bw.into_bytes());
}

fn put_timestamp(bw: &mut BitWriter, id: u32, ts: u64) {
    bw.put(8, (id << 4) | ((((ts >> 30) & 0x07) << 1) as u32) | 1);
    bw.put(16, ((((ts >> 15) & 0x7FFF) << 1) | 1) as u32);
    bw.put(16, (((ts & 0x7FFF) << 1) | 1) as u32);
}

/// System ストリームをパケットに分ける。壊れた入力は読み飛ばす。
pub fn demux(stream: &[u8]) -> Vec<Packet> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= stream.len() {
        if stream[i] != 0 || stream[i + 1] != 0 || stream[i + 2] != 1 {
            i += 1;
            continue;
        }
        let code = stream[i + 3];
        match code {
            0xBA => i += PACK_HEADER,
            0xBB => {
                if i + 6 > stream.len() {
                    break;
                }
                let len = u16::from_be_bytes([stream[i + 4], stream[i + 5]]) as usize;
                i += 6 + len;
            }
            0xBE => {
                if i + 6 > stream.len() {
                    break;
                }
                let len = u16::from_be_bytes([stream[i + 4], stream[i + 5]]) as usize;
                i += 6 + len;
            }
            0xC0..=0xEF => {
                if i + 6 > stream.len() {
                    break;
                }
                let len = u16::from_be_bytes([stream[i + 4], stream[i + 5]]) as usize;
                let end = (i + 6 + len).min(stream.len());
                let mut p = i + 6;
                let mut pts = None;
                let mut dts = None;
                if p < end {
                    let b = stream[p];
                    if b & 0xF0 == 0x20 || b & 0xF0 == 0x30 {
                        if p + 5 <= end {
                            pts = Some(read_timestamp(&stream[p..p + 5]));
                            p += 5;
                            if b & 0xF0 == 0x30 && p + 5 <= end {
                                dts = Some(read_timestamp(&stream[p..p + 5]));
                                p += 5;
                            }
                        }
                    } else if b == 0x0F {
                        p += 1;
                    }
                }
                if p <= end {
                    out.push(Packet {
                        stream_id: code,
                        pts,
                        dts,
                        data: stream[p..end].to_vec(),
                    });
                }
                i = end;
            }
            _ => i += 4,
        }
    }
    out
}

/// ビデオ PES の連結から 1 ピクチャずつの ES を切り出す。
pub struct VideoAssembler {
    buf: Vec<u8>,
}

impl VideoAssembler {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
    }

    /// 受けたデータを追加し、完成したピクチャ (シーケンス/GOP ヘッダ込み) を返す。
    pub fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some(first) = find_picture_start(&self.buf, 0) else {
                break;
            };
            let Some(second) = find_picture_start(&self.buf, first + 4) else {
                break;
            };
            out.push(self.buf.drain(..second).collect());
        }
        out
    }

    /// 残りを 1 ピクチャとして返す。
    pub fn flush(&mut self) -> Option<Vec<u8>> {
        if self.buf.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.buf))
        }
    }
}

impl Default for VideoAssembler {
    fn default() -> Self {
        Self::new()
    }
}

fn read_timestamp(b: &[u8]) -> u64 {
    (((b[0] as u64 >> 1) & 0x07) << 30)
        | (((u16::from_be_bytes([b[1], b[2]]) as u64 >> 1) & 0x7FFF) << 15)
        | ((u16::from_be_bytes([b[3], b[4]]) as u64 >> 1) & 0x7FFF)
}

fn find_picture_start(data: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 4 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 && data[i + 3] == 0 {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mux_demux_roundtrip() {
        let es: Vec<u8> = (0..7000).map(|i| (i * 7) as u8).collect();
        let mut mux = Muxer::new();
        let stream = mux.mux_video(90000, None, &es);
        assert_eq!(stream.len() % PACK_SIZE, 0);
        let packets = demux(&stream);
        let video: Vec<u8> = packets
            .iter()
            .filter(|p| p.stream_id == VIDEO_ID)
            .flat_map(|p| p.data.clone())
            .collect();
        assert_eq!(&video[..es.len()], &es[..]);
        assert_eq!(packets[0].pts, Some(90000));
    }

    #[test]
    fn assembler_splits_pictures() {
        let mut es = Vec::new();
        let mut recruit = |len: usize| {
            let mut v = vec![0u8; len];
            v[..4].copy_from_slice(&[0, 0, 1, 0]);
            es.extend_from_slice(&v);
        };
        recruit(10);
        recruit(20);
        recruit(30);
        let mut a = VideoAssembler::new();
        let mut frames = a.push(&es);
        frames.extend(a.flush());
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].len(), 10);
        assert_eq!(frames[1].len(), 20);
    }
}
