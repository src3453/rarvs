//! MPEG-2 の I/P/B フレーム符号化 (フレーム / フィールド動き補償)。

use super::bits::BitWriter;
use super::vlc::*;
use super::{
    CodecFormat, EncodeParams, INTRA_MATRIX, NON_INTRA_MATRIX, PictureKind, PredMode, Yuv420,
    average_pred, pred_mb,
};
use rarvs_core::dct::{ZIGZAG, fdct, idct};
use rayon::prelude::*;
use std::collections::VecDeque;

/// 動きベクトルの f_code。フィールド予測とフレーム予測が混ざると予測子が
/// 2 倍系になるため、±32 画素 (half-pel ±64) では足りない。±64 画素まで許す。
const F_CODE: u32 = 4;
/// picture_coding_extension の motion_type。1 = フィールド、2 = フレーム。
const MT_FIELD: u32 = 1;
const MT_FRAME: u32 = 2;

/// マクロブロック 1 個ぶんの動き探索の結果 (全画素精度)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionVector {
    pub dx: i32,
    pub dy: i32,
    /// このベクトルでの SAD (0 ならスキップできる)
    pub sad: u32,
}

pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub q: u32,
    pub intra: bool,
    pub kind: PictureKind,
    /// 表示順のフレーム番号 (mod 1024)
    pub temporal: u32,
    pub gop_pos: u32,
    pub recon: Yuv420,
    pub bits: u64,
}

/// フレームぶんの動きの決定 (行ごとに並列に探索する)。
#[derive(Clone, Copy, Debug)]
enum MbMotion {
    P {
        mode: PredMode,
        sad: u32,
    },
    B {
        forward: Option<PredMode>,
        backward: Option<PredMode>,
    },
}

/// 表示順に入力されたフレームを符号化順 (I P B B …) に並べ替えて返す。
///
/// B フレームは次のアンカーが来るまで保持する。`push` の返り値は符号化順で、
/// 先頭がアンカー、続く B は表示順に並ぶ (アンカーより前に表示される)。
pub struct Encoder {
    format: CodecFormat,
    gop_pos: u32,
    temporal: u32,
    q_i: f32,
    q_p: f32,
    q_b: f32,
    /// 直前の表示順アンカーの再構成 (B の前方参照)
    prev: Option<Yuv420>,
    /// 次のアンカー待ちの B フレーム (入力順、表示順に等しい)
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

    /// 次に符号化するピクチャの種類。B のときは入力がバッファされる。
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

    /// 次に符号化するフレームが I フレームになるか (GOP の先頭か、参照が無い)。
    pub fn next_intra(&self, p: &EncodeParams) -> bool {
        self.prev.is_none() || self.next_kind(p) == PictureKind::I
    }

    /// 直近の表示順アンカーの再構成 (P / B の前方参照)。
    pub fn reference(&self) -> Option<&Yuv420> {
        self.prev.as_ref()
    }

    /// 表示順の 1 フレームを符号化する。B をバッファしたときは空を返す。
    pub fn push(&mut self, src: &Yuv420, p: &EncodeParams) -> Vec<EncodedFrame> {
        self.push_with_vectors(src, p, None)
    }

    /// フレーム内の動きベクトルを外から与えて符号化する (GPU で探索した P フレーム用)。
    /// `vectors` は [`Self::motion_vectors`] と同じ順で、P アンカーにだけ使う。
    pub fn push_with_vectors(
        &mut self,
        src: &Yuv420,
        p: &EncodeParams,
        vectors: Option<&[MotionVector]>,
    ) -> Vec<EncodedFrame> {
        match self.next_kind(p) {
            PictureKind::B => {
                self.pending.push_back((src.clone(), self.temporal));
                self.advance(p);
                return Vec::new();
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
                let motions = self.plan_motion(src, kind, forward.as_ref(), None, p, vectors);
                let anchor = self.encode_anchor(src, kind, forward.as_ref(), p, &motions);

                if p.fixed_q.is_none() {
                    let fps = self.format.frame_rate as f32;
                    let target = p.bitrate_kbps.max(200.0) * 1000.0 / fps.max(1.0);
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
                        None,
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

    /// P / B フレームの動きを全マクロブロックぶん求める。行ごとに並列に探索する。
    fn plan_motion(
        &self,
        src: &Yuv420,
        kind: PictureKind,
        forward: Option<&Yuv420>,
        backward: Option<&Yuv420>,
        p: &EncodeParams,
        vectors: Option<&[MotionVector]>,
    ) -> Vec<MbMotion> {
        let (mbw, mbh) = (self.format.mb_width(), self.format.mb_height());
        if kind == PictureKind::I {
            return Vec::new();
        }
        let limit = ((p.motion_search.min(16) as i32) / 2) * 2;
        let field_motion = p.field_motion;
        (0..mbh)
            .into_par_iter()
            .flat_map_iter(|my| {
                (0..mbw).map(move |mx| {
                    let (x0, y0) = (mx * 16, my * 16);
                    match kind {
                        PictureKind::P => {
                            let reference = forward.expect("P frame reference");
                            if let Some(v) = vectors.map(|v| v[my * mbw + mx]) {
                                MbMotion::P {
                                    mode: PredMode::Frame { dx: v.dx, dy: v.dy },
                                    sad: v.sad,
                                }
                            } else {
                                let (mode, sad) = search_mode(
                                    &src.y,
                                    src.width,
                                    &reference.y,
                                    reference.width,
                                    reference.height,
                                    x0,
                                    y0,
                                    limit,
                                    field_motion,
                                );
                                MbMotion::P { mode, sad }
                            }
                        }
                        PictureKind::B => {
                            let f = forward.expect("B forward reference");
                            let b = backward.expect("B backward reference");
                            let (forward, backward) =
                                search_bidirectional(src, f, b, mx, my, limit, field_motion);
                            MbMotion::B { forward, backward }
                        }
                        PictureKind::I => unreachable!(),
                    }
                })
            })
            .collect()
    }

    /// アンカーフレーム (I / P) の量子化スケールを決めて符号化する。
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
        write_picture(&mut bw, f, kind, temporal, p.field_motion);

        let frame_pred_frame_dct = !p.field_motion;
        let (mbw, mbh) = (f.mb_width(), f.mb_height());
        for my in 0..mbh {
            bw.start_code((my + 1) as u8);
            bw.put(5, q);
            bw.put(1, 0); // extra_bit_slice
            let mut last_dc = [0i32; 3];
            let mut pmv = Predictor::default();
            let mut skip_run = 0u32;
            for mx in 0..mbw {
                let first = mx == 0;
                let last = mx + 1 == mbw;
                let motion = motions.get(my * mbw + mx).copied();
                let mb = build_mb(src, kind, forward, backward, mx, my, q, motion);

                if kind == PictureKind::I {
                    write_addr(&mut bw, skip_run + 1);
                    skip_run = 0;
                    pmv.reset();
                    write_itype(&mut bw, false);
                    if !frame_pred_frame_dct {
                        bw.put(1, 0); // dct_type = frame
                    }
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
                    pmv.reset_forward();
                    recon.copy_mb_from(forward.expect("P reference"), mx, my);
                    continue;
                }
                write_addr(&mut bw, skip_run + 1);
                skip_run = 0;

                match kind {
                    PictureKind::P => {
                        let typ = if mb.cbp == 0 {
                            PType::Motion
                        } else if mb.forward.is_some_and(PredMode::is_zero_frame) {
                            PType::Pattern
                        } else {
                            PType::MotionPattern
                        };
                        write_ptype(&mut bw, typ);
                        if typ.motion() {
                            if !frame_pred_frame_dct {
                                bw.put(2, motion_type(mb.forward.unwrap()));
                            }
                            if typ.pattern() && !frame_pred_frame_dct {
                                bw.put(1, 0); // dct_type = frame
                            }
                            let mode = mb.forward.expect("P motion vector");
                            write_mode(&mut bw, mode, 0, &mut pmv);
                        } else {
                            // pattern-only: ゼロ動きベクトル (予測子もリセット)
                            if !frame_pred_frame_dct {
                                bw.put(1, 0); // dct_type = frame
                            }
                            pmv.reset_forward();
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
                        if !frame_pred_frame_dct {
                            bw.put(2, motion_type(mb.forward.or(mb.backward).unwrap()));
                        }
                        if mb.cbp != 0 && !frame_pred_frame_dct {
                            bw.put(1, 0); // dct_type = frame
                        }
                        if let Some(mode) = mb.forward {
                            write_mode(&mut bw, mode, 0, &mut pmv);
                        }
                        if let Some(mode) = mb.backward {
                            write_mode(&mut bw, mode, 1, &mut pmv);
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

    /// P フレームの動きベクトルを全マクロブロックぶん求める (フレーム予測のみ)。
    /// 行ごとに並列に探索する。参照フレームが無いときは None。
    pub fn motion_vectors(&self, src: &Yuv420, search: u32) -> Option<Vec<MotionVector>> {
        let reference = self.prev.as_ref()?;
        let (mbw, mbh) = (self.format.mb_width(), self.format.mb_height());
        let limit = ((search.min(16) as i32) / 2) * 2;
        let (cw, cur) = (src.width, &src.y);
        let (rw, rh, rp) = (reference.width, reference.height, &reference.y);
        Some(
            (0..mbh)
                .into_par_iter()
                .flat_map_iter(|my| {
                    (0..mbw).map(move |mx| {
                        let (dx, dy, sad) =
                            search_frame_mode(cur, cw, rp, rw, rh, mx * 16, my * 16, limit);
                        MotionVector { dx, dy, sad }
                    })
                })
                .collect(),
        )
    }
}

fn write_addr(bw: &mut BitWriter, incr: u32) {
    write_addr_incr(bw, incr);
}

fn write_sequence(bw: &mut BitWriter, f: CodecFormat, p: &EncodeParams) {
    let bit_rate = ((p.bitrate_kbps.max(200.0) * 1000.0 / 400.0).round() as u32).clamp(1, 0x3FFFF);
    bw.start_code(0xB3);
    bw.put(12, f.width as u32);
    bw.put(12, f.height as u32);
    bw.put(4, if f.aspect == (16, 9) { 3 } else { 2 }); // 3 = 16:9, 2 = 4:3
    bw.put(4, f.frame_rate_code() as u32);
    bw.put(18, bit_rate);
    bw.put(1, 1);
    bw.put(10, 112);
    bw.put(1, 0); // constrained_parameters_flag
    bw.put(1, 0); // load_intra_quantiser_matrix
    bw.put(1, 0); // load_non_intra_quantiser_matrix

    bw.start_code(0xB5);
    bw.put(4, 1); // sequence_extension
    bw.put(8, 0x48); // Main Profile @ Main Level
    bw.put(1, 0); // progressive_sequence
    bw.put(2, 1); // chroma_format 4:2:0
    bw.put(2, 0);
    bw.put(2, 0);
    bw.put(12, 0);
    bw.put(1, 1);
    bw.put(8, 0);
    bw.put(1, 0);
    bw.put(2, 0);
    bw.put(5, 0);

    bw.start_code(0xB5);
    bw.put(4, 2); // sequence_display_extension
    bw.put(3, if f.pal { 1 } else { 2 }); // video_format
    bw.put(1, 0); // colour_description
    bw.put(14, f.width as u32);
    bw.put(1, 1);
    bw.put(14, f.height as u32);
}

/// `open` なら closed_gop=0 (B が次の GOP の I を後方参照できる)。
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

fn write_picture(
    bw: &mut BitWriter,
    f: CodecFormat,
    kind: PictureKind,
    temporal: u32,
    field_motion: bool,
) {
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
    bw.put(16, 0xFFFF);

    bw.start_code(0xB5);
    bw.put(4, 8); // picture_coding_extension
    for _ in 0..4 {
        bw.put(4, F_CODE);
    }
    bw.put(2, 0); // intra_dc_precision
    bw.put(2, 3); // picture_structure = frame
    bw.put(1, 1); // top_field_first
    bw.put(1, (!field_motion) as u32); // frame_pred_frame_dct
    bw.put(1, 0); // concealment_motion_vectors
    bw.put(1, 0); // q_scale_type = linear
    bw.put(1, 0); // intra_vlc_format
    bw.put(1, 0); // alternate_scan
    bw.put(1, 0); // repeat_first_field
    bw.put(1, 0); // chroma_420_type
    bw.put(1, 0); // progressive_frame
    bw.put(1, 0); // composite_display_flag
    let _ = f;
}

/// 1 マクロブロックぶんの符号化前データ。
struct MbData {
    skip: bool,
    forward: Option<PredMode>,
    backward: Option<PredMode>,
    /// 6 ブロックの量子化レベル (ジグザグ順)
    levels: [[i32; 64]; 6],
    /// インター予測の画素 (マクロブロック内の 6 ブロック)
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
        Some(MbMotion::P { mode, sad }) => {
            fwd = Some(mode);
            skip = kind == PictureKind::P && sad == 0 && mode.is_zero_frame();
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
        let fpred = fwd.map(|m| pred_mb(forward.expect("forward reference"), m, mx, my));
        let bpred = bwd.map(|m| pred_mb(backward.expect("backward reference"), m, mx, my));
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
                    .clamp(-2047.0, 2047.0) as i32;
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
                    .clamp(-2047.0, 2047.0) as i32;
            }
            // 非イントラ先頭係数の ±1 は専用の 2 bit 符号になる。デコーダ間で
            // 再構成値がずれるのを避けるため、ここでは 0 に落として汎用符号だけを使う。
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

/// ブロック `bi` の左上 (平面内) と、その平面の大きさ。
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

fn sad_frame(
    cur: &[u8],
    cw: usize,
    rp: &[u8],
    rw: usize,
    rh: usize,
    x0: usize,
    y0: usize,
    dx: i32,
    dy: i32,
) -> u32 {
    let mut s = 0u32;
    for y in 0..16 {
        let ry = (y0 as i32 + y as i32 + dy).clamp(0, rh as i32 - 1) as usize;
        for x in 0..16 {
            let rx = (x0 as i32 + x as i32 + dx).clamp(0, rw as i32 - 1) as usize;
            s += (cur[(y0 + y) * cw + x0 + x] as i32 - rp[ry * rw + rx] as i32).unsigned_abs();
        }
    }
    s
}

/// フィールド `field` の 16×8 ブロックの SAD。`dy` はフィールドライン単位。
#[allow(clippy::too_many_arguments)]
fn sad_field(
    cur: &[u8],
    cw: usize,
    rp: &[u8],
    rw: usize,
    rh: usize,
    x0: usize,
    y0: usize,
    field: usize,
    select: usize,
    dx: i32,
    dy: i32,
) -> u32 {
    let mut s = 0u32;
    let fh = (rh / 2) as i32;
    for y in 0..8 {
        let cy = y0 + 2 * y + field;
        let line = ((y0 / 2) as i32 + y as i32 + dy).clamp(0, fh - 1) as usize;
        let ry = 2 * line + select;
        for x in 0..16 {
            let rx = (x0 as i32 + x as i32 + dx).clamp(0, rw as i32 - 1) as usize;
            s += (cur[cy * cw + x0 + x] as i32 - rp[ry * rw + rx] as i32).unsigned_abs();
        }
    }
    s
}

fn search<F: Fn(i32, i32) -> u32>(sad: F, limit: i32) -> (i32, i32, u32) {
    let mut best = (0i32, 0i32);
    let mut best_sad = sad(0, 0);
    if limit <= 0 {
        return (0, 0, best_sad);
    }
    let mut c = (0i32, 0i32);
    let mut step = limit;
    while step >= 2 {
        let (cx, cy) = c;
        for dy in [-step, 0, step] {
            for dx in [-step, 0, step] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let v = (cx + dx, cy + dy);
                if v.0.abs() > limit || v.1.abs() > limit {
                    continue;
                }
                let s = sad(v.0, v.1);
                if s < best_sad {
                    best_sad = s;
                    best = v;
                }
            }
        }
        c = best;
        step -= 2;
    }
    (best.0, best.1, best_sad)
}

#[allow(clippy::too_many_arguments)]
fn search_frame_mode(
    cur: &[u8],
    cw: usize,
    rp: &[u8],
    rw: usize,
    rh: usize,
    x0: usize,
    y0: usize,
    limit: i32,
) -> (i32, i32, u32) {
    search(
        |dx, dy| sad_frame(cur, cw, rp, rw, rh, x0, y0, dx, dy),
        limit,
    )
}

/// フィールドモードの探索。各フィールドで参照フィールド (select) とベクトルを選ぶ。
#[allow(clippy::too_many_arguments)]
fn search_field_mode(
    cur: &[u8],
    cw: usize,
    rp: &[u8],
    rw: usize,
    rh: usize,
    x0: usize,
    y0: usize,
    limit: i32,
) -> (PredMode, u32) {
    let mut dx = [0i32; 2];
    let mut dy = [0i32; 2];
    let mut select = [0u8; 2];
    let mut total = 0u32;
    for field in 0..2 {
        let mut best = (0i32, 0i32, u32::MAX, 0usize);
        for sel in 0..2 {
            let (x, y, sad) = search(
                |vx, vy| sad_field(cur, cw, rp, rw, rh, x0, y0, field, sel, vx, vy),
                limit,
            );
            if sad < best.2 {
                best = (x, y, sad, sel);
            }
        }
        dx[field] = best.0;
        dy[field] = best.1;
        select[field] = best.3 as u8;
        total += best.2;
    }
    (PredMode::Field { dx, dy, select }, total)
}

/// フレーム予測とフィールド予測のうち SAD の小さい方を選ぶ。
#[allow(clippy::too_many_arguments)]
fn search_mode(
    cur: &[u8],
    cw: usize,
    rp: &[u8],
    rw: usize,
    rh: usize,
    x0: usize,
    y0: usize,
    limit: i32,
    field_motion: bool,
) -> (PredMode, u32) {
    let (dx, dy, sad) = search_frame_mode(cur, cw, rp, rw, rh, x0, y0, limit);
    if !field_motion {
        return (PredMode::Frame { dx, dy }, sad);
    }
    let (mode, fsad) = search_field_mode(cur, cw, rp, rw, rh, x0, y0, limit);
    if fsad < sad {
        (mode, fsad)
    } else {
        (PredMode::Frame { dx, dy }, sad)
    }
}

/// B フレームの双方向候補 (前方 / 後方 / 双方向、フレーム / フィールド) から選ぶ。
#[allow(clippy::too_many_arguments)]
fn search_bidirectional(
    src: &Yuv420,
    forward: &Yuv420,
    backward: &Yuv420,
    mx: usize,
    my: usize,
    limit: i32,
    field_motion: bool,
) -> (Option<PredMode>, Option<PredMode>) {
    let x0 = mx * 16;
    let y0 = my * 16;
    let (fx, fy, fs) = search_frame_mode(
        &src.y,
        src.width,
        &forward.y,
        forward.width,
        forward.height,
        x0,
        y0,
        limit,
    );
    let (bx, by, bs) = search_frame_mode(
        &src.y,
        src.width,
        &backward.y,
        backward.width,
        backward.height,
        x0,
        y0,
        limit,
    );
    let fmode = PredMode::Frame { dx: fx, dy: fy };
    let bmode = PredMode::Frame { dx: bx, dy: by };
    let mut best: (Option<PredMode>, Option<PredMode>, u32) = (None, None, u32::MAX);
    let mut consider = |f: Option<PredMode>, b: Option<PredMode>, sad: u32| {
        if sad < best.2 {
            best = (f, b, sad);
        }
    };
    consider(Some(fmode), None, fs);
    consider(None, Some(bmode), bs);
    consider(
        Some(fmode),
        Some(bmode),
        sad_interp(src, forward, backward, fmode, bmode, mx, my),
    );
    if field_motion {
        let (ff, ffs) = search_field_mode(
            &src.y,
            src.width,
            &forward.y,
            forward.width,
            forward.height,
            x0,
            y0,
            limit,
        );
        let (bf, bfs) = search_field_mode(
            &src.y,
            src.width,
            &backward.y,
            backward.width,
            backward.height,
            x0,
            y0,
            limit,
        );
        consider(Some(ff), None, ffs);
        consider(None, Some(bf), bfs);
        consider(
            Some(ff),
            Some(bf),
            sad_interp(src, forward, backward, ff, bf, mx, my),
        );
    }
    (best.0, best.1)
}

/// 双方向予測の SAD (MPEG-2 の `(a + b + 1) >> 1` で平均する)。
fn sad_interp(
    src: &Yuv420,
    forward: &Yuv420,
    backward: &Yuv420,
    fmode: PredMode,
    bmode: PredMode,
    mx: usize,
    my: usize,
) -> u32 {
    let a = pred_mb(forward, fmode, mx, my);
    let b = pred_mb(backward, bmode, mx, my);
    let (x0, y0) = (mx * 16, my * 16);
    let mut sad = 0u32;
    for bi in 0..4 {
        let (sx, sy) = match bi {
            0 => (x0, y0),
            1 => (x0 + 8, y0),
            2 => (x0, y0 + 8),
            _ => (x0 + 8, y0 + 8),
        };
        for v in 0..8 {
            for u in 0..8 {
                let p = ((a[bi][v * 8 + u] as u16 + b[bi][v * 8 + u] as u16 + 1) >> 1) as i32;
                sad += (src.y[(sy + v) * src.width + sx + u] as i32 - p).unsigned_abs();
            }
        }
    }
    sad
}

/// 動きベクトルの予測子。`dirs[dir][field]` の y はフィールドモードで 2 倍に保持する
/// (MPEG-2 / ffmpeg と同じ表し方)。
#[derive(Default)]
struct Predictor {
    dirs: [[[i32; 2]; 2]; 2],
}

impl Predictor {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn reset_forward(&mut self) {
        self.dirs[0] = [[0, 0]; 2];
    }
}

fn motion_type(mode: PredMode) -> u32 {
    if mode.is_field() { MT_FIELD } else { MT_FRAME }
}

fn write_mode(bw: &mut BitWriter, mode: PredMode, dir: usize, pmv: &mut Predictor) {
    let last = &mut pmv.dirs[dir];
    match mode {
        PredMode::Frame { dx, dy } => {
            write_motion(bw, dx * 2 - last[0][0], F_CODE);
            write_motion(bw, dy * 2 - last[0][1], F_CODE);
            last[0] = [dx * 2, dy * 2];
            last[1] = last[0];
        }
        PredMode::Field { dx, dy, select } => {
            for f in 0..2 {
                bw.put(1, select[f] as u32);
                write_motion(bw, dx[f] * 2 - last[f][0], F_CODE);
                write_motion(bw, dy[f] * 2 - (last[f][1] >> 1), F_CODE);
                last[f] = [dx[f] * 2, dy[f] * 4];
            }
        }
    }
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
    debug_assert!(
        intra || levels[0].unsigned_abs() != 1,
        "±1 の先頭係数は build_mb で 0 に落とすこと"
    );
    let mut run = 0u32;
    let mut any = false;
    for zz in start..64 {
        let l = levels[zz];
        if l == 0 {
            run += 1;
        } else {
            write_rl(bw, run, l);
            run = 0;
            any = true;
        }
    }
    if intra || any {
        write_eob(bw);
    }
    dc
}

fn dequant_intra(level: i32, q: u32, w: u32) -> i32 {
    (level * q as i32 * w as i32) >> 4
}

fn dequant_non(level: i32, q: u32, w: u32) -> i32 {
    let l = level.unsigned_abs() as i32;
    let v = ((2 * l + 1) * q as i32 * w as i32) >> 5;
    let v = (v - 1) | 1;
    if level < 0 { -v } else { v }
}

fn reconstruct(levels: &[i32; 64], intra: bool, q: u32, matrix: &[u8; 64], dc: i32) -> [f32; 64] {
    let mut coef = [0i32; 64];
    let mut mismatch;
    if intra {
        coef[0] = dc * 8;
        mismatch = coef[0] ^ 1;
        for zz in 1..64 {
            let i = ZIGZAG[zz];
            if levels[zz] != 0 {
                let v = dequant_intra(levels[zz], q, matrix[i] as u32);
                coef[i] = v;
                mismatch ^= v;
            }
        }
    } else {
        mismatch = 1;
        for zz in 0..64 {
            let i = ZIGZAG[zz];
            if levels[zz] != 0 {
                let v = dequant_non(levels[zz], q, matrix[i] as u32);
                coef[i] = v;
                mismatch ^= v;
            }
        }
    }
    coef[63] ^= mismatch & 1;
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
            frame_rate: 30,
            frame_rate_num: 30,
            frame_rate_den: 1,
            pal: false,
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
            frame_rate: 30,
            frame_rate_num: 30,
            frame_rate_den: 1,
            pal: false,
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
