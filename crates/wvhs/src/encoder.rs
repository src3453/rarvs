//! 記録側: 画像 → 2 トラックの TCI 信号 (FM 変調器の入力)。論文 Fig.5 の順に処理する。
//!
//! 1. R'G'B' → Y', Pb, Pr。輝度は 768 画素、色差は 256 画素 × 1032 ラインに再標本化
//! 2. フィールドに分け、色差は垂直フィルタを掛けてから線順次にする (奇数ライン Pb, 偶数ライン Pr)
//! 3. ラインをフィールド内の奇数・偶数で Sub / Main トラックに分け、TCI 多重 (色差 → 輝度) と同期を付ける
//! 4. テンポラル・エンファシス (1 フレーム前の同じラインとの差)
//! 5. 垂直ブランキングに CAL を入れる
//! 6. 水平エンファシス → ホワイト / ダーククリップ
//!
//! 垂直エンファシスは論文に特性がないので入れていない。

use crate::format::*;
use crate::signal::*;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct EncoderConfig {
    pub temporal: TemporalEmphasis,
}

/// 1 フィールドぶんの成分 (輝度 768 × 516、線順次の色差 256 × 516)
struct FieldPlanes {
    y: Vec<f32>,
    /// 行ごとに Pb (Sub の行) または Pr (Main の行)
    c: Vec<f32>,
}

pub struct Encoder {
    cfg: EncoderConfig,
    /// フィールドの偶奇ごとに、テンポラル・エンファシスを掛ける前の TCI 信号 (1 フレーム前)
    history: [Option<[Vec<f32>; 2]>; 2],
}

impl Encoder {
    pub fn new(cfg: EncoderConfig) -> Self {
        Self { cfg, history: [None, None] }
    }

    /// 1 フレーム (2 フィールド) を記録する。入力の大きさは任意 (16:9 の画面として 768 × 1032 に合わせる)
    pub fn encode_frame(&mut self, pic: &Picture) -> [TciField; 2] {
        let planes = split_planes(pic);
        [0u8, 1].map(|parity| self.encode_field(&planes, parity))
    }

    fn encode_field(&mut self, (y, pb, pr): &(Vec<f32>, Vec<f32>, Vec<f32>), parity: u8) -> TciField {
        let fp = field_planes(y, pb, pr, parity);
        let mut out = TciField::blank(parity);
        for track in Track::BOTH {
            let buf = &mut out.tracks[track as usize];
            buf.par_chunks_mut(TCI_LINE_SAMPLES).enumerate().for_each(|(line, l)| {
                sync_and_blank(l);
                if line < VBLANK_LINES {
                    if line == CAL_LINE {
                        cal_line(l);
                    }
                    return;
                }
                let row = track.row(line - VBLANK_LINES);
                let c = &fp.c[row * C_SAMPLES..(row + 1) * C_SAMPLES];
                for (o, v) in l[C_START..C_START + C_SAMPLES].iter_mut().zip(c) {
                    *o = level::C_ZERO + level::C_GAIN * v;
                }
                let yr = &fp.y[row * Y_SAMPLES..(row + 1) * Y_SAMPLES];
                for (o, v) in l[Y_START..Y_START + Y_SAMPLES].iter_mut().zip(yr) {
                    *o = level::BLACK + (level::WHITE - level::BLACK) * v;
                }
            });
        }

        // テンポラル・エンファシス (有効ラインの映像区間だけ)
        let te = self.cfg.temporal;
        let prev = self.history[parity as usize].replace(out.tracks.clone());
        if let (true, Some(prev)) = (te.enabled, prev) {
            for (cur, prev) in out.tracks.iter_mut().zip(&prev) {
                cur.par_chunks_mut(TCI_LINE_SAMPLES)
                    .zip(prev.par_chunks(TCI_LINE_SAMPLES))
                    .skip(VBLANK_LINES)
                    .for_each(|(c, p)| {
                        for r in active_ranges() {
                            for (x, xp) in c[r.clone()].iter_mut().zip(&p[r]) {
                                *x = te.pre(*x, *xp);
                            }
                        }
                    });
            }
        }

        // 水平エンファシスとクリップ
        let emph = FirstOrder::pre_emphasis(TCI_CLOCK_HZ);
        for buf in out.tracks.iter_mut() {
            buf.par_chunks_mut(TCI_LINE_SAMPLES).for_each(|l| {
                emph.run(l);
                for v in l.iter_mut() {
                    *v = v.clamp(level::DARK_CLIP, level::WHITE_CLIP);
                }
            });
        }
        out
    }
}

/// 画像 → 輝度 768 × 1032、色差 256 × 1032 の平面
fn split_planes(pic: &Picture) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = pic.width * pic.height;
    let (mut y, mut pb, mut pr) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
    for (i, &rgb) in pic.data.iter().enumerate() {
        [y[i], pb[i], pr[i]] = rgb_to_ypbpr(rgb);
    }
    let h = ACTIVE_LINES_PER_FRAME;
    (
        resample_plane(&y, pic.width, pic.height, Y_SAMPLES, h),
        resample_plane(&pb, pic.width, pic.height, C_SAMPLES, h),
        resample_plane(&pr, pic.width, pic.height, C_SAMPLES, h),
    )
}

/// フレームの平面からフィールドを取り出し、色差を線順次にする
fn field_planes(y: &[f32], pb: &[f32], pr: &[f32], parity: u8) -> FieldPlanes {
    let rows = ACTIVE_LINES_PER_FIELD;
    let frame_row = |r: usize| 2 * r + parity as usize;
    let mut fy = vec![0f32; rows * Y_SAMPLES];
    for r in 0..rows {
        let s = frame_row(r) * Y_SAMPLES;
        fy[r * Y_SAMPLES..(r + 1) * Y_SAMPLES].copy_from_slice(&y[s..s + Y_SAMPLES]);
    }
    // 線順次にする前の垂直フィルタ (フィールド内で [1 2 1] / 4。係数は仮定)
    let mut fc = vec![0f32; rows * C_SAMPLES];
    for r in 0..rows {
        let src = if Track::of_row(r) == Track::Sub { pb } else { pr };
        let at = |rr: usize, x: usize| src[frame_row(rr) * C_SAMPLES + x];
        let (up, dn) = (r.saturating_sub(1), (r + 1).min(rows - 1));
        for x in 0..C_SAMPLES {
            fc[r * C_SAMPLES + x] = 0.25 * (at(up, x) + 2.0 * at(r, x) + at(dn, x));
        }
    }
    FieldPlanes { y: fy, c: fc }
}

/// 同期とブランキングだけのライン
fn sync_and_blank(l: &mut [f32]) {
    l.fill(level::BLANK);
    l[SYNC].fill(level::SYNC);
}

/// CAL: 輝度の区間の前半を黒、後半を白にする (波形は仮定。論文 Fig.7 は形のみ)
fn cal_line(l: &mut [f32]) {
    let half = Y_SAMPLES / 2;
    l[C_START..C_START + C_SAMPLES].fill(level::C_ZERO);
    l[Y_START..Y_START + half].fill(level::BLACK);
    l[Y_START + half..Y_START + Y_SAMPLES].fill(level::WHITE);
}
