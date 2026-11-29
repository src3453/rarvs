//! W-VHS (家庭用ハイビジョン VTR) の経路。記録 (エンコード) → 2 トラックのテープ → 再生 (デコード) を通す。
//!
//! MUSE と同じく 1125/60 のフレーム (2 フィールド) 単位で、CPU (rayon) で処理する。出力は MUSE の処理格子
//! (1122 × 1032、16:9) に合わせるので、プレビュー・録画・書き出しは MUSE の経路をそのまま使う。
//! MUSE も有効なら、MUSE の受信画を W-VHS で録って再生する ([`crate::muse::HdChain`])。

use crate::muse::FORMAT;
use vhs_core::params::WvhsParams;
use wvhs::format::{DECODED_HEIGHT, DECODED_WIDTH, TCI_CLOCK_HZ};
use wvhs::signal::{Picture, Resampler};
use wvhs::{Decoder, DecoderConfig, Encoder, EncoderConfig, Tape, TapeConfig, TemporalEmphasis};

/// 記録側・再生側を作り直す必要がある設定
#[derive(Clone, Copy, PartialEq)]
struct Key {
    rec_temporal: bool,
    play_temporal: bool,
}

fn tape_config(p: &WvhsParams) -> TapeConfig {
    let g = 1.0 + p.gain_mismatch_pct / 100.0;
    TapeConfig {
        noise: p.noise.max(0.0),
        channel_bw_hz: p.channel_mhz.max(1.0) * 1e6,
        gain: [1.0, g],
        offset: [0.0, p.offset_mismatch],
        rf_level: [p.sub_rf.clamp(0.0, 2.0), p.main_rf.clamp(0.0, 2.0)],
        wow_ns: p.wow_ns.max(0.0),
        jitter_ns: p.jitter_ns.max(0.0),
        head_jitter_ns: p.head_jitter_ns.max(0.0),
        skew_ns: p.skew_ns,
        dropouts_per_field: p.dropouts_per_field.max(0.0),
        dropout_us: p.dropout_us.max(0.1),
        clog_rate: p.clog_rate.clamp(0.0, 1.0),
        clog_fields: p.clog_fields.max(1.0),
        ..TapeConfig::default()
    }
}

fn decoder_config(p: &WvhsParams) -> DecoderConfig {
    DecoderConfig {
        temporal: TemporalEmphasis { enabled: p.play_temporal, ..Default::default() },
        cal: p.cal,
        tbc: p.tbc,
        tbc_range: p.tbc_range_us.max(0.0) * 1e-6 * TCI_CLOCK_HZ,
        doc: p.doc,
    }
}

pub struct WvhsChain {
    key: Key,
    enc: Encoder,
    tape: Tape,
    dec: Decoder,
    seed: u64,
    /// 通算フィールド番号
    field: u64,
    /// 768 → 1122 の水平補間
    widen: Resampler,
}

impl WvhsChain {
    pub fn new(p: &WvhsParams, seed: u64) -> Self {
        let key = Key { rec_temporal: p.rec_temporal, play_temporal: p.play_temporal };
        Self {
            key,
            enc: Encoder::new(EncoderConfig {
                temporal: TemporalEmphasis { enabled: p.rec_temporal, ..Default::default() },
            }),
            tape: Tape::new(tape_config(p)),
            dec: Decoder::new(decoder_config(p)),
            seed,
            field: 0,
            widen: Resampler::new(DECODED_WIDTH, FORMAT.size.0),
        }
    }

    /// R'G'B' (0..1) の画像を 1 フレーム通し、RGBA8 (1122 × 1032) を `out` に書く
    pub fn process(&mut self, pic: &Picture, p: &WvhsParams, out: &mut Vec<u8>) {
        let key = Key { rec_temporal: p.rec_temporal, play_temporal: p.play_temporal };
        if key != self.key {
            *self = Self::new(p, self.seed);
        }
        self.tape.set_config(tape_config(p));
        self.dec.set_config(decoder_config(p));
        let fields = self.enc.encode_frame(pic);
        let fields = [0, 1].map(|i| self.tape.process(&fields[i], self.seed, self.field + i as u64));
        self.field += 2;
        let dec = self.dec.decode_frame(&fields);
        self.to_rgba(&dec, out);
    }

    fn to_rgba(&self, p: &Picture, out: &mut Vec<u8>) {
        use rayon::prelude::*;
        let w = FORMAT.size.0;
        debug_assert_eq!((p.width, p.height), (DECODED_WIDTH, DECODED_HEIGHT));
        out.clear();
        out.resize(w * p.height * 4, 255);
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            let src = &p.data[y * p.width..(y + 1) * p.width];
            let mut ch = vec![0f32; p.width];
            let mut wide = vec![0f32; w];
            for c in 0..3 {
                for (d, s) in ch.iter_mut().zip(src) {
                    *d = s[c];
                }
                self.widen.apply(&ch, 1, &mut wide);
                for (x, v) in wide.iter().enumerate() {
                    row[x * 4 + c] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        });
    }
}

/// RGBA8 / R'G'B' 8 bit の画像を W-VHS の入力にする
pub fn picture_from_rgb8(data: &[u8], width: usize, height: usize, stride: usize) -> Picture {
    let data = data
        .chunks_exact(stride)
        .take(width * height)
        .map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0))
        .collect();
    Picture { width, height, data }
}
