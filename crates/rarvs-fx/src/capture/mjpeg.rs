//! Motion JPEG 風の圧縮 (ビットストリームは作らず、画質への影響だけを再現する)。
//!
//! 1 枚ずつ独立した JPEG として圧縮する。フレーム間の予測がないので、誤差は次のフレームへ残らず、
//! 動きの激しさで画質も変わらない。その代わり同じビットレートでは粗くなり、直流成分まで
//! 量子化されるので、平らな所が 8×8 のタイル状に見える。

use super::Plane;
use super::codec::{CodecStats, vlc_bits};
use crate::params::CaptureParams;
use rarvs_core::dct::{ZIGZAG, fdct, idct};
use rayon::prelude::*;

/// JPEG 規格 (ITU-T T.81) 付属書 K の量子化表の例。輝度 (ラスタ順)
const LUMA: [f32; 64] = [
    16., 11., 10., 16., 24., 40., 51., 61., //
    12., 12., 14., 19., 26., 58., 60., 55., //
    14., 13., 16., 24., 40., 57., 69., 56., //
    14., 17., 22., 29., 51., 87., 80., 62., //
    18., 22., 37., 56., 68., 109., 103., 77., //
    24., 35., 55., 64., 81., 104., 113., 92., //
    49., 64., 78., 87., 103., 121., 120., 101., //
    72., 92., 95., 98., 112., 100., 103., 99., //
];

/// 同じく色差
const CHROMA: [f32; 64] = [
    17., 18., 24., 47., 99., 99., 99., 99., //
    18., 21., 26., 66., 99., 99., 99., 99., //
    24., 26., 56., 99., 99., 99., 99., 99., //
    47., 66., 99., 99., 99., 99., 99., 99., //
    99., 99., 99., 99., 99., 99., 99., 99., //
    99., 99., 99., 99., 99., 99., 99., 99., //
    99., 99., 99., 99., 99., 99., 99., 99., //
    99., 99., 99., 99., 99., 99., 99., 99., //
];

/// 表の倍率の範囲 (品質 1〜100 に当たる 50〜0.02)
const SCALE_MIN: f32 = 0.02;
const SCALE_MAX: f32 = 50.0;

pub struct Mjpeg {
    /// 量子化表の倍率 (1 が品質 50)
    scale: f32,
    pub stats: CodecStats,
}

impl Default for Mjpeg {
    fn default() -> Self {
        Self { scale: 1.0, stats: CodecStats::default() }
    }
}

/// 1 平面を圧縮・復号し、発生符号量 [bit] を返す
fn code_plane(p: &mut Plane, table: &[f32; 64]) -> u64 {
    let w = p.w;
    p.data
        .par_chunks_mut(8 * w)
        .map(|rows| {
            let mut bits = 0u64;
            let mut dc = 0f32;
            for bx in (0..w).step_by(8) {
                let mut px = [0f32; 64];
                for y in 0..8 {
                    for x in 0..8 {
                        px[y * 8 + x] = rows[y * w + bx + x] - 128.0;
                    }
                }
                let mut c = fdct(&px);
                // DC は左のブロックとの差を符号化する
                let level = (c[0] / table[0]).round();
                bits += 3 + (32 - ((level - dc).abs() as u32).leading_zeros()) as u64;
                dc = level;
                c[0] = level * table[0];
                let mut run = 0;
                for &z in &ZIGZAG[1..] {
                    let l = (c[z] / table[z]).round();
                    c[z] = l * table[z];
                    if l == 0.0 {
                        run += 1;
                    } else {
                        bits += vlc_bits(run, l.abs() as u32) as u64;
                        run = 0;
                    }
                }
                bits += 4; // EOB
                let px = idct(&c);
                for y in 0..8 {
                    for x in 0..8 {
                        rows[y * w + bx + x] = (px[y * 8 + x] + 128.0).round().clamp(0.0, 255.0);
                    }
                }
            }
            bits
        })
        .sum()
}

impl Mjpeg {
    pub fn encode(&mut self, planes: &mut [Plane; 3], p: &CaptureParams, frame_rate: f32) {
        let scaled = |t: &[f32; 64]| t.map(|v| (v * self.scale).round().clamp(1.0, 255.0));
        let (luma, chroma) = (scaled(&LUMA), scaled(&CHROMA));
        let coded: u64 = planes.iter_mut().enumerate().map(|(i, pl)| code_plane(pl, if i == 0 { &luma } else { &chroma })).sum();
        // VLC 長の近似は実際より長めに出るので補正する (`codec` と同じ)。5000 bit はフレームごとに付くヘッダと表
        let bits = (coded as f32 * 0.7) as u64 + 5000;
        self.stats = CodecStats { bits, q: luma[0], intra_frame: true };

        let target = p.bitrate_kbps.max(50.0) * 1000.0 / frame_rate;
        let k = 0.1 + 0.6 * p.rate_control.clamp(0.0, 1.0);
        let f = (bits as f32 / target).powf(k).clamp(0.5, 2.0);
        self.scale = (self.scale * f).clamp(SCALE_MIN, SCALE_MAX);
    }
}
