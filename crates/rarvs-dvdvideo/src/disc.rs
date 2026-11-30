//! ディスクの読み取り誤り (傷・指紋・ECC)。

use crate::params::DvdVideoParams;
use rarvs_core::rng::Rng;

/// DVD の ECC で確実に直るバースト長の目安 [バイト]
const ECC_CORRECTABLE: u32 = 16;

/// ビットストリームに誤りを加える。返り値は誤りイベント数。
pub fn apply(data: &mut [u8], p: &DvdVideoParams, rng: &mut Rng, frame_rate: f32) -> u32 {
    // ヘッダとスタートコードは ECC で守られている扱いにする
    let mut protected = vec![false; data.len()];
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            for k in i..(i + 4).min(data.len()) {
                protected[k] = true;
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    // 最初のスライスより前 (シーケンス・ピクチャヘッダ) も守る
    let start = data
        .windows(4)
        .position(|w| w[0] == 0 && w[1] == 0 && w[2] == 1 && (0x01..=0xAF).contains(&w[3]))
        .map(|v| v + 4)
        .unwrap_or(data.len());
    if start >= data.len() {
        return 0;
    }
    let fps = frame_rate.max(1.0);
    let mut events = 0;

    let single = poisson(rng, p.read_error_rate.max(0.0) / fps);
    for _ in 0..single {
        let at = start + (rng.uniform() * (data.len() - start) as f32) as usize;
        if protected[at] {
            continue;
        }
        if p.ecc && rng.uniform() >= p.ecc_miss.clamp(0.0, 1.0) {
            continue;
        }
        data[at] ^= 1 << (rng.next_u64() & 7);
        events += 1;
    }

    let bursts = poisson(rng, p.scratch_rate.max(0.0) / fps);
    for _ in 0..bursts {
        let len = (rng.exponential(p.scratch_length.max(1.0)).ceil() as usize).max(1);
        let at = start + (rng.uniform() * (data.len() - start) as f32) as usize;
        let end = (at + len).min(data.len());
        if p.ecc && len as u32 <= ECC_CORRECTABLE {
            continue;
        }
        let detected = p.ecc && rng.uniform() >= p.ecc_miss.clamp(0.0, 1.0);
        for i in at..end {
            if protected[i] {
                continue;
            }
            if detected {
                // ECC が誤りを検出して修整に回す: データは使われず、デコーダは次のスライスまで失う
                data[i] = 0;
            } else if rng.uniform() < p.scratch_density.clamp(0.0, 1.0) {
                data[i] ^= 1 << (rng.next_u64() & 7);
            }
        }
        events += 1;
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
