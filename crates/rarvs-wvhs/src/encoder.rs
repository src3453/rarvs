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
#[derive(Default)]
struct FieldPlanes {
    y: Vec<f32>,
    /// 行ごとに Pb (Sub の行) または Pr (Main の行)
    c: Vec<f32>,
}

/// フレームごとに使い回す作業領域 (大きなバッファを毎フレーム確保するとページフォールトで遅い)
#[derive(Default)]
struct Scratch {
    /// 入力の大きさの Y, Pb, Pr
    src: [Vec<f32>; 3],
    /// 縦横分離の再標本化の中間
    tmp: [Vec<f32>; 3],
    /// 輝度 768 × 1032、色差 256 × 1032
    planes: [Vec<f32>; 3],
    field: FieldPlanes,
}

pub struct Encoder {
    cfg: EncoderConfig,
    /// フィールドの偶奇ごとに、テンポラル・エンファシスを掛ける前の TCI 信号 (1 フレーム前)
    history: [Option<[Vec<f32>; 2]>; 2],
    scratch: Scratch,
    /// 記録したフレーム数 (DATA ラインのタイムコード)
    frame: u64,
}

impl Encoder {
    pub fn new(cfg: EncoderConfig) -> Self {
        Self { cfg, history: [None, None], scratch: Scratch::default(), frame: 0 }
    }

    /// 1 フレーム (2 フィールド) を記録する。入力の大きさは任意 (16:9 の画面として 768 × 1032 に合わせる)
    pub fn encode_frame(&mut self, pic: &Picture) -> [TciField; 2] {
        let mut out = [TciField::blank(0), TciField::blank(1)];
        self.encode_frame_into(pic, &mut out);
        out
    }

    /// [`Self::encode_frame`] と同じ。`out` のバッファを使い回す
    pub fn encode_frame_into(&mut self, pic: &Picture, out: &mut [TciField; 2]) {
        split_planes(pic, &mut self.scratch);
        for (parity, f) in out.iter_mut().enumerate() {
            self.encode_field(parity as u8, f);
        }
        self.frame = self.frame.wrapping_add(1);
    }

    fn encode_field(&mut self, parity: u8, out: &mut TciField) {
        let [y, pb, pr] = &self.scratch.planes;
        field_planes(y, pb, pr, parity, &mut self.scratch.field);
        let fp = &self.scratch.field;
        let frame = self.frame;
        out.reset(parity);
        for track in Track::BOTH {
            let buf = &mut out.tracks[track as usize];
            buf.par_chunks_mut(TCI_LINE_SAMPLES).enumerate().for_each(|(line, l)| {
                sync_and_blank(l);
                if line < VBLANK_LINES {
                    if line == CAL_LINE {
                        cal_line(l);
                    }
                    if line == DATA_LINE {
                        data_line(l, frame);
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
        // 履歴はその場で掛ける前の値に入れ替える (同期・ブランキングは毎フレーム同じなので映像区間だけでよい)
        let te = self.cfg.temporal;
        match &mut self.history[parity as usize] {
            Some(prev) if te.enabled => {
                for (cur, prev) in out.tracks.iter_mut().zip(prev.iter_mut()) {
                    cur.par_chunks_mut(TCI_LINE_SAMPLES)
                        .zip(prev.par_chunks_mut(TCI_LINE_SAMPLES))
                        .skip(VBLANK_LINES)
                        .for_each(|(c, p)| {
                            for r in active_ranges() {
                                for (x, xp) in c[r.clone()].iter_mut().zip(&mut p[r]) {
                                    let raw = *x;
                                    *x = te.pre(raw, *xp);
                                    *xp = raw;
                                }
                            }
                        });
                }
            }
            Some(prev) => {
                for (p, c) in prev.iter_mut().zip(&out.tracks) {
                    p.clone_from(c);
                }
            }
            h @ None => *h = Some(out.tracks.clone()),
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
    }
}

/// 画像 → 輝度 768 × 1032、色差 256 × 1032 の平面 (`sc.planes`)
fn split_planes(pic: &Picture, sc: &mut Scratch) {
    let (w, n) = (pic.width, pic.width * pic.height);
    for v in sc.src.iter_mut() {
        v.resize(n, 0.0);
    }
    let [y, pb, pr] = &mut sc.src;
    y.par_chunks_mut(w)
        .zip(pb.par_chunks_mut(w))
        .zip(pr.par_chunks_mut(w))
        .zip(pic.data.par_chunks(w))
        .for_each(|(((y, pb), pr), src)| {
            for (i, &rgb) in src.iter().enumerate() {
                [y[i], pb[i], pr[i]] = rgb_to_ypbpr(rgb);
            }
        });
    let h = ACTIVE_LINES_PER_FRAME;
    let [sy, spb, spr] = &sc.src;
    let [ty, tpb, tpr] = &mut sc.tmp;
    let [oy, opb, opr] = &mut sc.planes;
    rayon::join(
        || resample_plane_into(sy, w, pic.height, Y_SAMPLES, h, ty, oy),
        || {
            rayon::join(
                || resample_plane_into(spb, w, pic.height, C_SAMPLES, h, tpb, opb),
                || resample_plane_into(spr, w, pic.height, C_SAMPLES, h, tpr, opr),
            )
        },
    );
}

/// フレームの平面からフィールドを取り出し、色差を線順次にする
fn field_planes(y: &[f32], pb: &[f32], pr: &[f32], parity: u8, out: &mut FieldPlanes) {
    let rows = ACTIVE_LINES_PER_FIELD;
    let frame_row = |r: usize| 2 * r + parity as usize;
    let fy = &mut out.y;
    fy.resize(rows * Y_SAMPLES, 0.0);
    for r in 0..rows {
        let s = frame_row(r) * Y_SAMPLES;
        fy[r * Y_SAMPLES..(r + 1) * Y_SAMPLES].copy_from_slice(&y[s..s + Y_SAMPLES]);
    }
    // 線順次にする前の垂直フィルタ (フィールド内で [1 2 1] / 4。係数は仮定)
    let fc = &mut out.c;
    fc.resize(rows * C_SAMPLES, 0.0);
    for r in 0..rows {
        let src = if Track::of_row(r) == Track::Sub { pb } else { pr };
        let at = |rr: usize, x: usize| src[frame_row(rr) * C_SAMPLES + x];
        let (up, dn) = (r.saturating_sub(1), (r + 1).min(rows - 1));
        for x in 0..C_SAMPLES {
            fc[r * C_SAMPLES + x] = 0.25 * (at(up, x) + 2.0 * at(r, x) + at(dn, x));
        }
    }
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

/// DATA: 128 ビット NRZ のタイムコード (ビットレートは仮定)。1 を白、0 を黒で送る。
/// 実機のモニタで垂直位置がずれると、このラインが画面の上端に白黒の刻みとして見える
fn data_line(l: &mut [f32], frame: u64) {
    l[C_START..C_START + C_SAMPLES].fill(level::C_ZERO);
    let bits = data_bits(frame);
    let per = Y_SAMPLES / DATA_BITS;
    for (i, &one) in bits.iter().enumerate() {
        let x = i * per;
        let end = if i + 1 == DATA_BITS { Y_SAMPLES } else { x + per };
        l[Y_START + x..Y_START + end].fill(if one { level::WHITE } else { level::BLACK });
    }
}

/// DATA ラインのビット列。8 ビットごとの刻みに、フレーム番号の 1 のビットを黒として重ねる
fn data_bits(frame: u64) -> [bool; DATA_BITS] {
    let mut bits = [true; DATA_BITS];
    for i in (0..DATA_BITS).step_by(8) {
        bits[i] = false;
    }
    for i in 0..16 {
        if (frame >> i) & 1 != 0 {
            bits[16 + i] = false;
        }
    }
    bits
}
