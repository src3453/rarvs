//! CD-ROM XA Mode 2 Form 2 のセクター化と読み取り誤り。
//!
//! Video CD の MPEG データは 2324 バイトの Form 2 セクターに載る。
//! 1 セクター = 12 バイトの sync + 4 バイトのヘッダ + 8 バイトのサブヘッダ + 2324 バイト。
//! 読み取り誤りはセクターヘッダを壊さず、ユーザーデータだけに与える。

use rarvs_core::rng::Rng;
use serde::{Deserialize, Serialize};

pub const RAW_SIZE: usize = 2352;
pub const USER_SIZE: usize = 2324;
const SECTORS_PER_SEC: f32 = 75.0;
/// 最初のトラックの先頭セクター (00:02:00)。
const START_SECTOR: u32 = 150;

/// ディスクの読み取り誤り。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DiscParams {
    /// ECC/CIRC で直る程度の小さい誤りの頻度 [回/秒]
    pub read_error_rate: f32,
    /// 傷・指紋などによるバースト誤りの頻度 [回/秒]
    pub scratch_rate: f32,
    /// バースト誤り 1 回の平均の長さ [バイト]
    pub scratch_length: f32,
    /// バースト区間内のバイト誤り率 (0..1)
    pub scratch_density: f32,
    /// 誤り訂正を行う。短い誤りは直り、長い誤りは検出して修整に回る
    pub error_correction: bool,
    /// 訂正しきれない誤りを検出し損ねる確率
    pub ecc_miss: f32,
}

impl Default for DiscParams {
    fn default() -> Self {
        Self {
            read_error_rate: 0.0,
            scratch_rate: 0.0,
            scratch_length: 48.0,
            scratch_density: 0.15,
            error_correction: true,
            ecc_miss: 0.05,
        }
    }
}

/// セクター列としての Video CD。
pub struct Disc {
    sectors: Vec<[u8; USER_SIZE]>,
    /// 実際の system stream の長さ (最後のセクターのパディングを除く)。
    len: usize,
}

impl Disc {
    /// System ストリームをセクターに分ける。
    pub fn sectorize(stream: &[u8]) -> Self {
        let mut sectors = Vec::with_capacity(stream.len().div_ceil(USER_SIZE));
        for chunk in stream.chunks(USER_SIZE) {
            let mut sector = [0u8; USER_SIZE];
            sector[..chunk.len()].copy_from_slice(chunk);
            sectors.push(sector);
        }
        Self {
            sectors,
            len: stream.len(),
        }
    }

    pub fn sector_count(&self) -> usize {
        self.sectors.len()
    }

    pub fn stream_len(&self) -> usize {
        self.len
    }

    /// 生の 2352 バイトセクター列 (sync / ヘッダ / サブヘッダ込み)。
    pub fn raw(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.sectors.len() * RAW_SIZE);
        for (i, data) in self.sectors.iter().enumerate() {
            let addr = START_SECTOR + i as u32;
            let min = addr / (75 * 60);
            let sec = (addr / 75) % 60;
            let frame = addr % 75;
            out.extend_from_slice(&[
                0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
            ]);
            out.extend_from_slice(&[bcd(min as u8), bcd(sec as u8), bcd(frame as u8), 0x02]);
            out.extend_from_slice(&[0, 0, 0x60, 0, 0, 0, 0x60, 0]);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]); // EDC (検証はしない)
        }
        out
    }

    /// 読み取る。誤りを与えた場合は `conceal` でセクターをゼロにする (ECC が
    /// 誤りを検出したが訂正できなかった、という扱い)。
    pub fn read(&self, p: &DiscParams, rng: &mut Rng) -> Vec<u8> {
        self.read_with_errors(p, rng).0
    }

    /// 読み取り誤りイベント数も返す。
    pub fn read_with_errors(&self, p: &DiscParams, rng: &mut Rng) -> (Vec<u8>, u32) {
        let mut data: Vec<u8> = self.sectors.concat();
        if self.sectors.is_empty() {
            return (data, 0);
        }
        let events = apply_errors(&mut data, p, rng);
        data.truncate(self.len);
        (data, events)
    }
}

fn bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

fn apply_errors(data: &mut [u8], p: &DiscParams, rng: &mut Rng) -> u32 {
    let mut events = 0;
    let single = poisson(rng, p.read_error_rate.max(0.0) / SECTORS_PER_SEC);
    for _ in 0..single {
        let at = (rng.uniform() * data.len() as f32) as usize;
        if at >= data.len() {
            continue;
        }
        if p.error_correction && rng.uniform() >= p.ecc_miss.clamp(0.0, 1.0) {
            continue;
        }
        data[at] ^= 1 << (rng.next_u64() & 7);
        events += 1;
    }
    let bursts = poisson(rng, p.scratch_rate.max(0.0) / SECTORS_PER_SEC);
    for _ in 0..bursts {
        let len = (rng.exponential(p.scratch_length.max(1.0)).ceil() as usize).max(1);
        let at = (rng.uniform() * data.len() as f32) as usize;
        let end = (at + len).min(data.len());
        if p.error_correction && len <= 16 {
            continue;
        }
        let detected = p.error_correction && rng.uniform() >= p.ecc_miss.clamp(0.0, 1.0);
        events += 1;
        for i in at..end {
            if detected {
                data[i] = 0;
            } else if rng.uniform() < p.scratch_density.clamp(0.0, 1.0) {
                data[i] ^= 1 << (rng.next_u64() & 7);
            }
        }
    }
    events
}

fn poisson(rng: &mut Rng, mean: f32) -> u32 {
    if mean <= 0.0 {
        return 0;
    }
    let limit = (-mean.min(30.0)).exp();
    let mut k = 0;
    let mut prod = rng.uniform();
    while prod > limit {
        k += 1;
        prod *= rng.uniform();
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sector_roundtrip() {
        let stream: Vec<u8> = (0..10_000).map(|i| (i * 13) as u8).collect();
        let disc = Disc::sectorize(&stream);
        assert_eq!(disc.sector_count(), 5);
        assert_eq!(disc.raw().len(), 5 * RAW_SIZE);
        let mut rng = Rng::derive(1, 0, 0, 2);
        let read = disc.read(&DiscParams::default(), &mut rng);
        assert_eq!(read, stream);
    }

    #[test]
    fn errors_are_deterministic_and_optional() {
        let stream: Vec<u8> = (0..8000).map(|i| (i * 3) as u8).collect();
        let disc = Disc::sectorize(&stream);
        let p = DiscParams {
            read_error_rate: 500.0,
            scratch_rate: 50.0,
            scratch_length: 64.0,
            error_correction: false,
            ..DiscParams::default()
        };
        let a = disc.read(&p, &mut Rng::derive(1, 0, 0, 5));
        let b = disc.read(&p, &mut Rng::derive(1, 0, 0, 5));
        assert_eq!(a, b);
        assert_ne!(a, stream);
    }
}
