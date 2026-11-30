//! MPEG-1 の I/P/B フレーム符号化 (フレーム動き補償、半画素精度)。

use super::vlc::*;
use super::{CodecFormat, EncodeParams, PictureKind, Yuv420};
use rarvs_core::dct::{ZIGZAG, fdct, idct};
use rarvs_mpeg2::bits::BitWriter;
use rarvs_mpeg2::{INTRA_MATRIX, NON_INTRA_MATRIX};
use rayon::prelude::*;
use std::collections::VecDeque;

/// 動きベクトルの f_code。±64 画素 (half-pel ±128) まで表現できる。
const F_CODE: u32 = 7;

/// 半画素精度の動きベクトル (half-pel 単位)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionVector {
    pub dx: i32,
    pub dy: i32,
    pub sad: u32,
}

pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub q: u32,
    pub intra: bool,
    pub kind: PictureKind,
    pub temporal: u32,
    pub gop_pos: u32,
    pub recon: Yuv420,
    pub bits: u64,
}

#[derive(Clone, Copy, Debug)]
enum MbMotion {
    P {
        dx: i32,
        dy: i32,
        sad: u32,
    },
    B {
        forward: Option<(i32, i32)>,
        backward: Option<(i32, i32)>,
    },
}

/// 表示順の入力を符号化順 (I P B B …) に並べ替える。
pub struct Encoder {
    format: CodecFormat,
    gop_pos: u32,
    temporal: u32,
    q_i: f32,
    q_p: f32,
    q_b: f32,
    prev: Option<Yuv420>,
    pending: VecDeque<(Yuv420, u32)>,
}

impl Encoder {
    pub fn new(format: CodecFormat) -> Self {
        Self {
            format,
            gop_pos: 0,
            temporal: 0,
            q_i: 5.0,
            q_p: 6.0,
            q_b: 7.0,
            prev: None,
            pending: VecDeque::new(),
        }
    }

    pub fn reset(&mut self) {
        self.gop_pos = 0;
        self.temporal = 0;
        self.prev = None;
        self.pending.clear();
    }

    pub fn next_kind(&self, p: &EncodeParams) -> PictureKind {
        let gop = p.gop_frames.max(1);
        let pos = self.gop_pos % gop;
        let b = p.b_frames.min(3);
        if pos == 0 {
            PictureKind::I
        } else if b > 0 && pos % (b + 1) != 0 {
            PictureKind::B
        } else {
            PictureKind::P
        }
    }

    pub fn next_intra(&self, p: &EncodeParams) -> bool {
        self.prev.is_none() || self.next_kind(p) == PictureKind::I
    }

    pub fn reference(&self) -> Option<&Yuv420> {
        self.prev.as_ref()
    }

    pub fn push(&mut self, src: &Yuv420, p: &EncodeParams) -> Vec<EncodedFrame> {
        match self.next_kind(p) {
            PictureKind::B => {
                self.pending.push_back((src.clone(), self.temporal));
                self.advance(p);
                Vec::new()
            }
            kind => {
                if let Some(q) = p.fixed_q {
                    // 固定 Q モードでは I/P/B すべて同じ量子化スケールを使う。
                    // ビットレート制御へ戻したときも、この Q から追従を始める。
                    let q = q.clamp(1, 31) as f32;
                    self.q_i = q;
                    self.q_p = q;
                    self.q_b = q;
                }
                let forward = self.prev.clone();
                let motions = self.plan_motion(src, kind, forward.as_ref(), None, p);
                let anchor = self.encode_anchor(src, kind, forward.as_ref(), p, &motions);

                if p.fixed_q.is_none() {
                    let target = p.bitrate_kbps.max(200.0) * 1000.0
                        / (self.format.frame_rate as f32).max(1.0);
                    let type_target = if kind == PictureKind::I {
                        target * 2.5
                    } else {
                        target
                    };
                    // オーバーシュートはこのフレームを符号化し直すのではなく、次の
                    // アンカーの q に反映する。再符号化は同じ絵の DCT/VLC をもう一度
                    // 回すため、内容によってフレーム時間が 2 倍に跳ねる。
                    self.update_rate(anchor.bits, type_target, kind, p);
                }

                let backward = anchor.recon.clone();
                let mut out = Vec::with_capacity(1 + self.pending.len());
                out.push(anchor);
                let q_b = self.q_b.round().clamp(1.0, 31.0) as u32;
                let pending: Vec<_> = self.pending.drain(..).collect();
                for (bsrc, temporal) in pending {
                    let motions = self.plan_motion(
                        &bsrc,
                        PictureKind::B,
                        forward.as_ref(),
                        Some(&backward),
                        p,
                    );
                    out.push(self.encode_picture(
                        &bsrc,
                        PictureKind::B,
                        forward.as_ref(),
                        Some(&backward),
                        temporal,
                        q_b,
                        p,
                        &motions,
                    ));
                }
                self.prev = Some(out[0].recon.clone());
                self.advance(p);
                out
            }
        }
    }

    fn advance(&mut self, p: &EncodeParams) {
        self.gop_pos = (self.gop_pos + 1) % p.gop_frames.max(1);
        self.temporal = (self.temporal + 1) % 1024;
    }

    fn update_rate(&mut self, bits: u64, type_target: f32, kind: PictureKind, p: &EncodeParams) {
        let ratio = (bits as f32 / type_target.max(1.0)).max(0.05);
        let k = 0.05 + 0.45 * p.rate_control.clamp(0.0, 1.0);
        let f = ratio.powf(k).clamp(0.5, 2.0);
        if kind == PictureKind::I {
            self.q_i = (self.q_i * f).clamp(1.0, 31.0);
            self.q_p = (self.q_p * f.sqrt()).clamp(1.0, 31.0);
        } else {
            self.q_p = (self.q_p * f).clamp(1.0, 31.0);
        }
        self.q_b = (self.q_p * 1.25).clamp(1.0, 31.0);
    }

    fn plan_motion(
        &self,
        src: &Yuv420,
        kind: PictureKind,
        forward: Option<&Yuv420>,
        backward: Option<&Yuv420>,
        p: &EncodeParams,
    ) -> Vec<MbMotion> {
        let (mbw, mbh) = (self.format.mb_width(), self.format.mb_height());
        if kind == PictureKind::I {
            return Vec::new();
        }
        let limit = (p.motion_search.min(16) as i32).max(1);
        (0..mbh)
            .into_par_iter()
            .flat_map_iter(|my| {
                (0..mbw).map(move |mx| match kind {
                    PictureKind::P => {
                        let reference = forward.expect("P frame reference");
                        let (dx, dy, sad) = search_half(src, reference, mx, my, limit);
                        MbMotion::P { dx, dy, sad }
                    }
                    PictureKind::B => {
                        let f = forward.expect("B forward reference");
                        let b = backward.expect("B backward reference");
                        let (forward, backward) = search_bidirectional(src, f, b, mx, my, limit);
                        MbMotion::B { forward, backward }
                    }
                    PictureKind::I => unreachable!(),
                })
            })
            .collect()
    }

    fn encode_anchor(
        &self,
        src: &Yuv420,
        kind: PictureKind,
        forward: Option<&Yuv420>,
        p: &EncodeParams,
        motions: &[MbMotion],
    ) -> EncodedFrame {
        let intra = kind == PictureKind::I;
        let q = if intra { self.q_i } else { self.q_p }
            .round()
            .clamp(1.0, 31.0) as u32;
        self.encode_picture(src, kind, forward, None, self.temporal, q, p, motions)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_picture(
        &self,
        src: &Yuv420,
        kind: PictureKind,
        forward: Option<&Yuv420>,
        backward: Option<&Yuv420>,
        temporal: u32,
        q: u32,
        p: &EncodeParams,
        motions: &[MbMotion],
    ) -> EncodedFrame {
        let f = self.format;
        let mut bw = BitWriter::new();
        let mut recon = Yuv420::new(f.width, f.height);
        if kind == PictureKind::I {
            write_sequence(&mut bw, f, p);
            write_gop(&mut bw, p.b_frames > 0);
        }
        write_picture(&mut bw, kind, temporal);

        let (mbw, mbh) = (f.mb_width(), f.mb_height());
        for my in 0..mbh {
            bw.start_code((my + 1) as u8);
            bw.put(5, q);
            bw.put(1, 0); // extra_bit_slice
            let mut last_dc = [0i32; 3];
            let mut pmv = [[0i32; 2]; 2];
            let mut skip_run = 0u32;
            for mx in 0..mbw {
                let first = mx == 0;
                let last = mx + 1 == mbw;
                let motion = motions.get(my * mbw + mx).copied();
                let mb = build_mb(src, kind, forward, backward, mx, my, q, motion);

                if kind == PictureKind::I {
                    write_addr(&mut bw, skip_run + 1);
                    skip_run = 0;
                    pmv = [[0, 0]; 2];
                    write_itype(&mut bw, false);
                    for bi in 0..6 {
                        let comp = if bi < 4 {
                            0
                        } else if bi == 4 {
                            1
                        } else {
                            2
                        };
                        let dc = write_block(&mut bw, &mb.levels[bi], true, comp, &mut last_dc);
                        let px = reconstruct(&mb.levels[bi], true, q, &INTRA_MATRIX, dc);
                        store_block(&mut recon, bi, mx, my, &[0f32; 64], &px, true);
                    }
                    continue;
                }

                if kind == PictureKind::P && mb.skip && !first && !last {
                    skip_run += 1;
                    pmv[0] = [0, 0];
                    recon.copy_mb_from(forward.expect("P reference"), mx, my);
                    continue;
                }
                write_addr(&mut bw, skip_run + 1);
                skip_run = 0;

                match kind {
                    PictureKind::P => {
                        let typ = if mb.cbp == 0 {
                            PType::Motion
                        } else if mb.forward == Some((0, 0)) {
                            PType::Pattern
                        } else {
                            PType::MotionPattern
                        };
                        write_ptype(&mut bw, typ);
                        if typ.motion() {
                            write_vec(&mut bw, mb.forward.unwrap(), &mut pmv[0]);
                        } else {
                            pmv[0] = [0, 0];
                        }
                        if typ.pattern() {
                            write_cbp(&mut bw, mb.cbp);
                        }
                    }
                    PictureKind::B => {
                        let typ = BType {
                            intra: false,
                            forward: mb.forward.is_some(),
                            backward: mb.backward.is_some(),
                            pattern: mb.cbp != 0,
                            quant: false,
                        };
                        write_btype(&mut bw, typ);
                        if let Some(v) = mb.forward {
                            write_vec(&mut bw, v, &mut pmv[0]);
                        }
                        if let Some(v) = mb.backward {
                            write_vec(&mut bw, v, &mut pmv[1]);
                        }
                        if mb.cbp != 0 {
                            write_cbp(&mut bw, mb.cbp);
                        }
                    }
                    PictureKind::I => unreachable!(),
                }

                for bi in 0..6 {
                    let pred = mb.pred[bi];
                    if mb.levels[bi].iter().all(|&v| v == 0) {
                        store_block(&mut recon, bi, mx, my, &pred, &[128f32; 64], false);
                        continue;
                    }
                    let dc = write_block(&mut bw, &mb.levels[bi], false, 0, &mut last_dc);
                    let px = reconstruct(&mb.levels[bi], false, q, &NON_INTRA_MATRIX, dc);
                    store_block(&mut recon, bi, mx, my, &pred, &px, false);
                }
            }
        }
        bw.align();
        let data = bw.into_bytes();
        let bits = data.len() as u64 * 8;
        EncodedFrame {
            data,
            q,
            intra: kind == PictureKind::I,
            kind,
            temporal,
            gop_pos: self.gop_pos,
            recon,
            bits,
        }
    }
}

fn write_addr(bw: &mut BitWriter, incr: u32) {
    write_addr_incr(bw, incr);
}

fn write_sequence(bw: &mut BitWriter, f: CodecFormat, p: &EncodeParams) {
    let bit_rate = ((p.bitrate_kbps.max(200.0) * 1000.0 / 400.0).round() as u32).clamp(1, 0x3FFFF);
    let vbv = ((p.bitrate_kbps.max(200.0) * 1000.0 * 20.0 / 575_964.5).floor() / 2.0)
        .round()
        .clamp(1.0, 1023.0) as u32;
    let (num, den) = if f.pal { (25, 1) } else { (30000, 1001) };
    let constrained = f.width <= 768
        && f.height <= 576
        && f.mb_width() * f.mb_height() <= 396
        && f.mb_width() * f.mb_height() * num <= 396 * 25 * den
        && num <= den * 30
        && p.motion_search < 128
        && vbv <= 20
        && p.bitrate_kbps <= 1856.0;

    bw.start_code(0xB3);
    bw.put(12, f.width as u32);
    bw.put(12, f.height as u32);
    bw.put(4, if f.aspect == (16, 9) { 3 } else { 2 }); // 3 = 16:9, 2 = 4:3
    bw.put(4, f.frame_rate_code() as u32);
    bw.put(18, bit_rate);
    bw.put(1, 1); // marker
    bw.put(10, vbv);
    bw.put(1, constrained as u32);
    bw.put(1, 0); // load_intra_quantiser_matrix
    bw.put(1, 0); // load_non_intra_quantiser_matrix
}

fn write_gop(bw: &mut BitWriter, open: bool) {
    bw.start_code(0xB8);
    bw.put(1, 0); // drop_frame_flag
    bw.put(5, 0);
    bw.put(6, 0);
    bw.put(1, 1); // marker
    bw.put(6, 0);
    bw.put(6, 0);
    bw.put(1, if open { 0 } else { 1 }); // closed_gop
    bw.put(1, 0); // broken_link
}

fn write_picture(bw: &mut BitWriter, kind: PictureKind, temporal: u32) {
    bw.start_code(0x00);
    bw.put(10, temporal);
    bw.put(
        3,
        match kind {
            PictureKind::I => 1,
            PictureKind::P => 2,
            PictureKind::B => 3,
        },
    );
    bw.put(16, 0xFFFF); // vbv_delay
    if kind != PictureKind::I {
        bw.put(1, 0); // full_pel_forward_vector = half-pel
        bw.put(3, F_CODE);
    }
    if kind == PictureKind::B {
        bw.put(1, 0); // full_pel_backward_vector = half-pel
        bw.put(3, F_CODE);
    }
    bw.put(1, 0); // extra_bit_picture
}

struct MbData {
    skip: bool,
    forward: Option<(i32, i32)>,
    backward: Option<(i32, i32)>,
    levels: [[i32; 64]; 6],
    pred: [[f32; 64]; 6],
    cbp: u32,
}

fn build_mb(
    src: &Yuv420,
    kind: PictureKind,
    forward: Option<&Yuv420>,
    backward: Option<&Yuv420>,
    mx: usize,
    my: usize,
    q: u32,
    motion: Option<MbMotion>,
) -> MbData {
    let intra = kind == PictureKind::I;
    let (mut fwd, mut bwd, mut skip) = (None, None, false);
    match motion {
        Some(MbMotion::P { dx, dy, sad }) => {
            fwd = Some((dx, dy));
            skip = kind == PictureKind::P && sad == 0 && dx == 0 && dy == 0;
        }
        Some(MbMotion::B {
            forward: f,
            backward: b,
        }) => {
            fwd = f;
            bwd = b;
        }
        None => {}
    }

    let mut pred = [[0f32; 64]; 6];
    if !intra {
        let fpred =
            fwd.map(|(dx, dy)| pred_mb(forward.expect("forward reference"), dx, dy, mx, my));
        let bpred =
            bwd.map(|(dx, dy)| pred_mb(backward.expect("backward reference"), dx, dy, mx, my));
        for bi in 0..6 {
            pred[bi] = match (&fpred, &bpred) {
                (Some(a), Some(b)) => average_pred(&a[bi], &b[bi]),
                (Some(a), None) => a[bi],
                (None, Some(b)) => b[bi],
                (None, None) => [128f32; 64],
            };
        }
    }

    let mut levels = [[0i32; 64]; 6];
    let mut cbp = 0u32;
    for bi in 0..6 {
        let (_, _, sx, sy) = block_pos(src, bi, mx, my);
        let mut px = [0f32; 64];
        let (sv, sw) = if bi < 4 {
            (&src.y, src.width)
        } else if bi == 4 {
            (&src.cb, src.cw())
        } else {
            (&src.cr, src.cw())
        };
        for v in 0..8 {
            for u in 0..8 {
                px[v * 8 + u] = sv[(sy + v) * sw + sx + u] as f32;
            }
        }
        let mut residual = [0f32; 64];
        if intra {
            for i in 0..64 {
                residual[i] = px[i] - 128.0;
            }
            let coef = fdct(&residual);
            levels[bi][0] = (coef[0] / 8.0).round().clamp(-128.0, 127.0) as i32;
            for zz in 1..64 {
                let i = ZIGZAG[zz];
                let w = INTRA_MATRIX[i] as f32;
                levels[bi][zz] = (coef[i] * 16.0 / (q as f32 * w))
                    .round()
                    .clamp(-255.0, 255.0) as i32;
            }
        } else {
            for i in 0..64 {
                residual[i] = px[i] - pred[bi][i];
            }
            let coef = fdct(&residual);
            for zz in 0..64 {
                let i = ZIGZAG[zz];
                let w = NON_INTRA_MATRIX[i] as f32;
                levels[bi][zz] = (coef[i] * 16.0 / (q as f32 * w))
                    .trunc()
                    .clamp(-255.0, 255.0) as i32;
            }
            // 非イントラ先頭係数の ±1 は 2 bit の特殊符号になる。汎用符号だけを
            // 使うため 0 に落とす (デコーダの再構成と一致させる)。
            if levels[bi][0].unsigned_abs() == 1 {
                levels[bi][0] = 0;
            }
        }
        if levels[bi].iter().any(|&v| v != 0) {
            cbp |= 1 << (5 - bi);
        }
    }
    MbData {
        skip: skip && cbp == 0,
        forward: fwd,
        backward: bwd,
        levels,
        pred,
        cbp,
    }
}

fn block_pos(src: &Yuv420, bi: usize, mx: usize, my: usize) -> (usize, usize, usize, usize) {
    let (x, y) = (mx * 16, my * 16);
    match bi {
        0 => (src.width, src.height, x, y),
        1 => (src.width, src.height, x + 8, y),
        2 => (src.width, src.height, x, y + 8),
        3 => (src.width, src.height, x + 8, y + 8),
        4 => (src.cw(), src.ch(), mx * 8, my * 8),
        _ => (src.cw(), src.ch(), mx * 8, my * 8),
    }
}

/// 半画素単位の動きベクトルで 1 マクロブロック (6 ブロック) を予測する。
pub(crate) fn pred_mb(
    reference: &Yuv420,
    dx: i32,
    dy: i32,
    mx: usize,
    my: usize,
) -> [[f32; 64]; 6] {
    let cdx = div2(dx);
    let cdy = div2(dy);
    let (x0, y0) = (mx * 16, my * 16);
    let mut out = [[0f32; 64]; 6];
    for bi in 0..6 {
        let (plane, pw, ph, sx, sy, vx, vy) = match bi {
            0 => (
                &reference.y,
                reference.width,
                reference.height,
                x0,
                y0,
                dx,
                dy,
            ),
            1 => (
                &reference.y,
                reference.width,
                reference.height,
                x0 + 8,
                y0,
                dx,
                dy,
            ),
            2 => (
                &reference.y,
                reference.width,
                reference.height,
                x0,
                y0 + 8,
                dx,
                dy,
            ),
            3 => (
                &reference.y,
                reference.width,
                reference.height,
                x0 + 8,
                y0 + 8,
                dx,
                dy,
            ),
            4 => (
                &reference.cb,
                reference.cw(),
                reference.ch(),
                mx * 8,
                my * 8,
                cdx,
                cdy,
            ),
            _ => (
                &reference.cr,
                reference.cw(),
                reference.ch(),
                mx * 8,
                my * 8,
                cdx,
                cdy,
            ),
        };
        for v in 0..8 {
            for u in 0..8 {
                out[bi][v * 8 + u] =
                    sample_half(plane, pw, ph, (sx + u) as i32, (sy + v) as i32, vx, vy);
            }
        }
    }
    out
}

/// half-pel 単位の変位で 1 画素を補間する。整数部は床、端はクランプ。
fn sample_half(plane: &[u8], pw: usize, ph: usize, x: i32, y: i32, dx: i32, dy: i32) -> f32 {
    let hx = 2 * x + dx;
    let hy = 2 * y + dy;
    let sx = hx.div_euclid(2);
    let sy = hy.div_euclid(2);
    let fx = hx.rem_euclid(2) != 0;
    let fy = hy.rem_euclid(2) != 0;
    let get = |px: i32, py: i32| -> u32 {
        let px = px.clamp(0, pw as i32 - 1) as usize;
        let py = py.clamp(0, ph as i32 - 1) as usize;
        plane[py * pw + px] as u32
    };
    let p00 = get(sx, sy);
    if fx && fy {
        ((p00 + get(sx + 1, sy) + get(sx, sy + 1) + get(sx + 1, sy + 1) + 2) >> 2) as f32
    } else if fx {
        ((p00 + get(sx + 1, sy) + 1) >> 1) as f32
    } else if fy {
        ((p00 + get(sx, sy + 1) + 1) >> 1) as f32
    } else {
        p00 as f32
    }
}

pub(crate) fn average_pred(a: &[f32; 64], b: &[f32; 64]) -> [f32; 64] {
    let mut out = [0f32; 64];
    for i in 0..64 {
        out[i] = ((a[i] as u32 + b[i] as u32 + 1) >> 1) as f32;
    }
    out
}

fn div2(v: i32) -> i32 {
    if v < 0 { -((-v) >> 1) } else { v >> 1 }
}

fn sad_half(cur: &Yuv420, reference: &Yuv420, mx: usize, my: usize, dx: i32, dy: i32) -> u32 {
    let (x0, y0) = (mx * 16, my * 16);
    let mut s = 0u32;
    for y in 0..16 {
        for x in 0..16 {
            let p = sample_half(
                &reference.y,
                reference.width,
                reference.height,
                (x0 + x) as i32,
                (y0 + y) as i32,
                dx,
                dy,
            );
            s += (cur.y[(y0 + y) * cur.width + x0 + x] as i32 - p as i32).unsigned_abs();
        }
    }
    s
}

fn search_half(
    cur: &Yuv420,
    reference: &Yuv420,
    mx: usize,
    my: usize,
    limit: i32,
) -> (i32, i32, u32) {
    let sad_px = |dx: i32, dy: i32| sad_half(cur, reference, mx, my, 2 * dx, 2 * dy);
    let mut best = (0i32, 0i32);
    let mut best_sad = sad_px(0, 0);
    let mut step = limit.max(1);
    loop {
        let (cx, cy) = best;
        let mut improved = false;
        for dy in [-step, 0, step] {
            for dx in [-step, 0, step] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (vx, vy) = (cx + dx, cy + dy);
                if vx.abs() > limit || vy.abs() > limit {
                    continue;
                }
                let s = sad_px(vx, vy);
                if s < best_sad {
                    best_sad = s;
                    best = (vx, vy);
                    improved = true;
                }
            }
        }
        if !improved || step <= 1 {
            break;
        }
        step = (step - 1).max(1);
    }
    // 半画素の微調整
    let mut best_half = (2 * best.0, 2 * best.1);
    for dy in [-1, 0, 1] {
        for dx in [-1, 0, 1] {
            if dx == 0 && dy == 0 {
                continue;
            }
            let (vx, vy) = (best_half.0 + dx, best_half.1 + dy);
            if vx.abs() > 2 * limit || vy.abs() > 2 * limit {
                continue;
            }
            let s = sad_half(cur, reference, mx, my, vx, vy);
            if s < best_sad {
                best_sad = s;
                best_half = (vx, vy);
            }
        }
    }
    (best_half.0, best_half.1, best_sad)
}

fn sad_both(
    cur: &Yuv420,
    fref: &Yuv420,
    bref: &Yuv420,
    mx: usize,
    my: usize,
    f: (i32, i32),
    b: (i32, i32),
) -> u32 {
    let (x0, y0) = (mx * 16, my * 16);
    let mut s = 0u32;
    for y in 0..16 {
        for x in 0..16 {
            let a = sample_half(
                &fref.y,
                fref.width,
                fref.height,
                (x0 + x) as i32,
                (y0 + y) as i32,
                f.0,
                f.1,
            );
            let c = sample_half(
                &bref.y,
                bref.width,
                bref.height,
                (x0 + x) as i32,
                (y0 + y) as i32,
                b.0,
                b.1,
            );
            let p = ((a as u32 + c as u32 + 1) >> 1) as i32;
            s += (cur.y[(y0 + y) * cur.width + x0 + x] as i32 - p).unsigned_abs();
        }
    }
    s
}

fn search_bidirectional(
    src: &Yuv420,
    forward: &Yuv420,
    backward: &Yuv420,
    mx: usize,
    my: usize,
    limit: i32,
) -> (Option<(i32, i32)>, Option<(i32, i32)>) {
    let (fx, fy, fs) = search_half(src, forward, mx, my, limit);
    let (bx, by, bs) = search_half(src, backward, mx, my, limit);
    let both = sad_both(src, forward, backward, mx, my, (fx, fy), (bx, by));
    if both < fs && both < bs {
        (Some((fx, fy)), Some((bx, by)))
    } else if fs <= bs {
        (Some((fx, fy)), None)
    } else {
        (None, Some((bx, by)))
    }
}

fn write_vec(bw: &mut BitWriter, v: (i32, i32), pmv: &mut [i32; 2]) {
    write_motion(bw, v.0 - pmv[0], F_CODE);
    write_motion(bw, v.1 - pmv[1], F_CODE);
    *pmv = [v.0, v.1];
}

fn write_block(
    bw: &mut BitWriter,
    levels: &[i32; 64],
    intra: bool,
    comp: usize,
    last_dc: &mut [i32; 3],
) -> i32 {
    let mut dc = 0;
    let start;
    if intra {
        dc = levels[0];
        let diff = dc - last_dc[comp];
        last_dc[comp] = dc;
        write_dc_diff(bw, diff, comp != 0);
        start = 1;
    } else {
        start = 0;
    }
    debug_assert!(intra || levels[0].unsigned_abs() != 1);
    let mut run = 0u32;
    for zz in start..64 {
        let l = levels[zz];
        if l == 0 {
            run += 1;
        } else {
            write_rl(bw, run, l);
            run = 0;
        }
    }
    write_eob(bw);
    dc
}

fn dequant_intra(level: i32, q: u32, w: u32) -> i32 {
    let l = level.unsigned_abs() as i32;
    let v = (l * q as i32 * w as i32) >> 4;
    let v = (v - 1) | 1;
    if level < 0 { -v } else { v }
}

fn dequant_non(level: i32, q: u32, w: u32) -> i32 {
    let l = level.unsigned_abs() as i32;
    let v = ((2 * l + 1) * q as i32 * w as i32) >> 5;
    let v = (v - 1) | 1;
    if level < 0 { -v } else { v }
}

fn reconstruct(levels: &[i32; 64], intra: bool, q: u32, matrix: &[u8; 64], dc: i32) -> [f32; 64] {
    let mut coef = [0i32; 64];
    if intra {
        coef[0] = dc * 8;
        for zz in 1..64 {
            let i = ZIGZAG[zz];
            if levels[zz] != 0 {
                coef[i] = dequant_intra(levels[zz], q, matrix[i] as u32);
            }
        }
    } else {
        for zz in 0..64 {
            let i = ZIGZAG[zz];
            if levels[zz] != 0 {
                coef[i] = dequant_non(levels[zz], q, matrix[i] as u32);
            }
        }
    }
    let f: [f32; 64] = coef.map(|v| v as f32);
    let mut px = idct(&f);
    for v in px.iter_mut() {
        *v = (*v + 128.0).round().clamp(0.0, 255.0);
    }
    px
}

fn store_block(
    recon: &mut Yuv420,
    bi: usize,
    mx: usize,
    my: usize,
    pred: &[f32; 64],
    px: &[f32; 64],
    intra: bool,
) {
    let (x, y) = (mx * 16, my * 16);
    let (sx, sy) = match bi {
        0 => (x, y),
        1 => (x + 8, y),
        2 => (x, y + 8),
        3 => (x + 8, y + 8),
        4 => (mx * 8, my * 8),
        _ => (mx * 8, my * 8),
    };
    for v in 0..8 {
        for u in 0..8 {
            let val = if intra {
                px[v * 8 + u]
            } else {
                pred[v * 8 + u] + px[v * 8 + u] - 128.0
            };
            let val = val.round().clamp(0.0, 255.0) as u8;
            match bi {
                0..=3 => recon.y[(sy + v) * recon.width + sx + u] = val,
                4 => {
                    let cw = recon.cw();
                    recon.cb[(sy + v) * cw + sx + u] = val;
                }
                _ => {
                    let cw = recon.cw();
                    recon.cr[(sy + v) * cw + sx + u] = val;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 量子化スケールは常に 1..=31 (MPEG-1/2 の構文) に収まる。
    #[test]
    fn quantiser_stays_in_range() {
        let format = CodecFormat {
            width: 352,
            height: 288,
            frame_rate: 25,
            frame_rate_num: 25,
            frame_rate_den: 1,
            pal: true,
            aspect: (4, 3),
        };
        let mut src = Yuv420::new(352, 288);
        let mut rng = 0x2545_f491u32;
        for v in src
            .y
            .iter_mut()
            .chain(src.cb.iter_mut())
            .chain(src.cr.iter_mut())
        {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = (rng >> 24) as u8;
        }
        let p = EncodeParams {
            bitrate_kbps: 200.0,
            ..EncodeParams::default()
        };
        let mut enc = Encoder::new(format);
        enc.q_i = 30.0;
        enc.q_p = 30.0;
        let out = enc.push(&src, &p);
        assert!(!out.is_empty());
        assert!(out.iter().all(|f| (1..=31).contains(&f.q)));
    }

    /// 固定 Q モードでは、目標ビットレートに関係なく指定した Q を I/P/B に使う。
    #[test]
    fn fixed_q_uses_specified_quantiser() {
        let format = CodecFormat {
            width: 352,
            height: 288,
            frame_rate: 25,
            frame_rate_num: 25,
            frame_rate_den: 1,
            pal: true,
            aspect: (4, 3),
        };
        let mut src = Yuv420::new(352, 288);
        let mut rng = 0x2545_f491u32;
        for v in src
            .y
            .iter_mut()
            .chain(src.cb.iter_mut())
            .chain(src.cr.iter_mut())
        {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = (rng >> 24) as u8;
        }
        let p = EncodeParams {
            bitrate_kbps: 200.0,
            b_frames: 2,
            fixed_q: Some(9),
            ..EncodeParams::default()
        };
        let mut enc = Encoder::new(format);
        let mut out = Vec::new();
        for _ in 0..6 {
            out.extend(enc.push(&src, &p));
        }
        assert!(!out.is_empty());
        assert!(
            out.iter().all(|f| f.q == 9),
            "q: {:?}",
            out.iter().map(|f| f.q).collect::<Vec<_>>()
        );
    }
}
