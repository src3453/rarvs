//! 素材用の最小限の WAV (48 kHz / 16 bit / モノラル) 読み書き。

use crate::SAMPLE_RATE;

pub fn parse(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("WAV ではありません".into());
    }
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut at, mut format_ok) = (12, false);
    while at + 8 <= bytes.len() {
        let size = u32_at(bytes, at + 4) as usize;
        let body = &bytes[at + 8..];
        let body = &body[..size.min(body.len())];
        match &bytes[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                let (tag, ch, rate, bits) = (u16_at(body, 0), u16_at(body, 2), u32_at(body, 4), u16_at(body, 14));
                if (tag, ch, rate, bits) != (1, 1, SAMPLE_RATE, 16) {
                    return Err(format!("48 kHz / 16 bit / モノラルの PCM が必要です (形式 {tag}, {ch} ch, {rate} Hz, {bits} bit)"));
                }
                format_ok = true;
            }
            b"data" if format_ok => {
                return Ok(body.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect());
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    Err("WAV に fmt か data がありません".into())
}

pub fn encode(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn round_trips() {
        let s = [0.0, 0.5, -0.5, -1.0];
        assert_eq!(super::parse(&super::encode(&s)).unwrap(), s);
        assert!(super::parse(b"RIFF").is_err());
    }
}
