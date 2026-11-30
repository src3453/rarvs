//! MPEG-2 の復号 (I/P/B、フレーム / フィールド動き補償)。
//! 壊れたビットストリームでも次のスライスから再同期する。

use super::bits::{BitReader, find_start_codes};
use super::vlc::*;
use super::{
    CodecFormat, INTRA_MATRIX, NON_INTRA_MATRIX, PictureKind, PredMode, Yuv420, average_pred,
    pred_mb,
};
use rarvs_core::dct::{ZIGZAG, idct};

const MT_FIELD: u32 = 1;
const MT_FRAME: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    /// エラー修整した (前のフレームで埋めた) マクロブロック数
    pub concealed_mbs: u32,
    /// 復号に失敗したスライス数
    pub errors: u32,
}

pub struct DecodedFrame {
    pub yuv: Yuv420,
    pub intra: bool,
    pub kind: PictureKind,
    pub q: u32,
    pub stats: DecodeStats,
}

/// 符号化順の入力を復号する。参照は表示順で保持する:
/// `prev` = 直前のアンカー、`next` = 直近に復号したアンカー (B の後方参照)。
pub struct Decoder {
    format: CodecFormat,
    prev: Option<Yuv420>,
    next: Option<Yuv420>,
}

impl Decoder {
    pub fn new(format: CodecFormat) -> Self {
        Self {
            format,
            prev: None,
            next: None,
        }
    }

    pub fn reset(&mut self) {
        self.prev = None;
        self.next = None;
    }

    pub fn decode(&mut self, stream: &[u8], concealment: bool) -> Option<DecodedFrame> {
        let f = self.format;
        let codes = find_start_codes(stream);
        if codes.is_empty() {
            return None;
        }
        let mut have_picture = false;
        let mut kind = PictureKind::I;
        let mut f_code = 1u32;
        let mut q_scale_type = 0u32;
        let mut frame_pred_frame_dct = true;
        let mut intra_dc_precision = 0u32;
        let mut q = 8u32;
        let mut recon: Option<Yuv420> = None;
        let mut rows = vec![false; f.mb_height()];
        let mut stats = DecodeStats::default();

        for (idx, &(pos, code)) in codes.iter().enumerate() {
            let next = codes.get(idx + 1).map(|v| v.0).unwrap_or(stream.len());
            match code {
                0x00 => {
                    if have_picture {
                        break;
                    }
                    let mut br = BitReader::new(&stream[pos + 4..next]);
                    let _temporal = br.bits(10)?;
                    let ptype = br.bits(3)?;
                    let _vbv = br.bits(16)?;
                    kind = match ptype {
                        1 => PictureKind::I,
                        2 => PictureKind::P,
                        3 => PictureKind::B,
                        _ => return None,
                    };
                    have_picture = true;
                    // 参照は復号順ではなく表示順で選ぶ。
                    let base = match kind {
                        PictureKind::B => self.prev.as_ref().or(self.next.as_ref()),
                        PictureKind::P => self.next.as_ref().or(self.prev.as_ref()),
                        PictureKind::I => None,
                    };
                    let mut r = if concealment { base.cloned() } else { None }
                        .unwrap_or_else(|| Yuv420::new(f.width, f.height));
                    r.width = f.width;
                    r.height = f.height;
                    recon = Some(r);
                }
                0xB5 => {
                    if have_picture {
                        let mut br = BitReader::new(&stream[pos + 4..next]);
                        if let Some(id) = br.bits(4) {
                            if id == 8 {
                                let f0x = br.bits(4).unwrap_or(0).max(1);
                                let f0y = br.bits(4).unwrap_or(0).max(1);
                                let _f1x = br.bits(4).unwrap_or(0).max(1);
                                let _f1y = br.bits(4).unwrap_or(0).max(1);
                                f_code = f0x.min(f0y);
                                intra_dc_precision = br.bits(2).unwrap_or(0);
                                let structure = br.bits(2).unwrap_or(0);
                                let _top = br.bit();
                                frame_pred_frame_dct = br.bit().unwrap_or(1) != 0;
                                let _conceal = br.bit();
                                q_scale_type = br.bit().unwrap_or(0);
                                let _intra_vlc = br.bit();
                                let _alt = br.bit();
                                let _rff = br.bit();
                                let _c420 = br.bit();
                                let _prog = br.bit();
                                let _comp = br.bit();
                                if structure != 3 {
                                    return None;
                                }
                            }
                        }
                    }
                }
                1..=0xAF if have_picture => {
                    if let Some(r) = recon.as_mut() {
                        let my = code as usize - 1;
                        if my < rows.len() {
                            rows[my] = true;
                            let forward = match kind {
                                PictureKind::B => self.prev.as_ref(),
                                PictureKind::P => self.next.as_ref().or(self.prev.as_ref()),
                                PictureKind::I => None,
                            };
                            let backward = if kind == PictureKind::B {
                                self.next.as_ref()
                            } else {
                                None
                            };
                            decode_slice(
                                &stream[pos + 4..next],
                                my,
                                r,
                                forward,
                                backward,
                                kind,
                                f_code,
                                q_scale_type,
                                frame_pred_frame_dct,
                                intra_dc_precision,
                                concealment,
                                &mut stats,
                            );
                            q = last_q(&stream[pos + 4..next], q_scale_type).unwrap_or(q);
                        }
                    }
                }
                _ => {}
            }
        }
        let yuv = recon?;
        if concealment {
            let mbw = f.mb_width();
            let missing = rows.iter().filter(|r| !**r).count() as u32;
            stats.concealed_mbs += missing * mbw as u32;
        }
        if kind != PictureKind::B {
            let new_prev = self.next.take().or_else(|| self.prev.take());
            self.prev = new_prev;
            self.next = Some(yuv.clone());
        }
        Some(DecodedFrame {
            yuv,
            intra: kind == PictureKind::I,
            kind,
            q,
            stats,
        })
    }
}

fn last_q(data: &[u8], q_scale_type: u32) -> Option<u32> {
    let mut br = BitReader::new(data);
    let q = br.bits(5)?;
    Some(if q_scale_type == 1 {
        nonlinear_q(q)
    } else {
        q.max(1)
    })
}

fn nonlinear_q(q: u32) -> u32 {
    const TABLE: [u32; 32] = [
        0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 44, 48, 52,
        56, 60, 64, 68, 72, 76, 80, 88,
    ];
    TABLE.get(q as usize).copied().unwrap_or(88)
}

#[allow(clippy::too_many_arguments)]
fn decode_slice(
    data: &[u8],
    my: usize,
    recon: &mut Yuv420,
    forward: Option<&Yuv420>,
    backward: Option<&Yuv420>,
    kind: PictureKind,
    f_code: u32,
    q_scale_type: u32,
    frame_pred_frame_dct: bool,
    intra_dc_precision: u32,
    concealment: bool,
    stats: &mut DecodeStats,
) -> bool {
    let mbw = recon.width / 16;
    let mut br = BitReader::new(data);
    let mut q = match br.bits(5) {
        Some(v) => v,
        None => {
            stats.errors += 1;
            return false;
        }
    };
    if q_scale_type == 1 {
        q = nonlinear_q(q);
    }
    if q == 0 {
        stats.errors += 1;
        return false;
    }
    let mut extra = match br.bit() {
        Some(v) => v,
        None => {
            stats.errors += 1;
            return false;
        }
    };
    while extra == 1 {
        if br.bits(8).is_none() {
            stats.errors += 1;
            return false;
        }
        extra = match br.bit() {
            Some(v) => v,
            None => {
                stats.errors += 1;
                return false;
            }
        };
    }

    let mut mb_x = 0usize;
    let mut last_dc = [0i32; 3];
    let mut pmv = [[[0i32; 2]; 2]; 2];
    let mut errors = 0;

    while mb_x < mbw {
        // マクロブロック・アドレスのインクリメント (33 はエスケープ)
        let mut skipped = 0u32;
        let mut got = false;
        loop {
            match read_addr_code(&mut br) {
                Some(35) => return errors == 0,
                Some(33) => skipped += 33,
                Some(34) => {}
                Some(c) => {
                    skipped += c as u32;
                    got = true;
                    break;
                }
                None => break,
            }
        }
        if !got {
            errors += 1;
            stats.errors += errors;
            conceal_row(recon, forward.or(backward), mb_x, my, concealment, stats);
            return false;
        }
        for _ in 0..skipped {
            if mb_x >= mbw {
                break;
            }
            match kind {
                PictureKind::I => errors += 1,
                PictureKind::P => {
                    copy_mb(recon, forward, mb_x, my);
                    pmv[0] = [[0, 0]; 2];
                }
                // B のスキップは直前のマクロブロックの動きを再利用する。ここでは
                // 前方参照で埋める (自前のエンコーダは B のスキップを出さない)。
                PictureKind::B => copy_mb(recon, forward.or(backward), mb_x, my),
            }
            mb_x += 1;
        }
        if mb_x >= mbw {
            break;
        }

        let ok = decode_mb(
            &mut br,
            recon,
            forward,
            backward,
            kind,
            f_code,
            q,
            q_scale_type,
            frame_pred_frame_dct,
            intra_dc_precision,
            mb_x,
            my,
            &mut last_dc,
            &mut pmv,
        );
        if !ok {
            errors += 1;
            stats.errors += errors;
            conceal_row(recon, forward.or(backward), mb_x, my, concealment, stats);
            return false;
        }
        mb_x += 1;
    }
    stats.errors += errors;
    true
}

#[allow(clippy::too_many_arguments)]
fn decode_mb(
    br: &mut BitReader,
    recon: &mut Yuv420,
    forward: Option<&Yuv420>,
    backward: Option<&Yuv420>,
    kind: PictureKind,
    f_code: u32,
    q: u32,
    q_scale_type: u32,
    frame_pred_frame_dct: bool,
    intra_dc_precision: u32,
    mx: usize,
    my: usize,
    last_dc: &mut [i32; 3],
    pmv: &mut [[[i32; 2]; 2]; 2],
) -> bool {
    let mut q = q;
    let intra;
    let quant;
    let mut has_forward = false;
    let mut has_backward = false;
    let mut pattern = false;
    match kind {
        PictureKind::I => {
            quant = match read_itype(br) {
                Some(v) => v,
                None => return false,
            };
            intra = true;
        }
        PictureKind::P => {
            let t = match read_ptype(br) {
                Some(v) => v,
                None => return false,
            };
            intra = t.intra();
            quant = t.quant();
            has_forward = t.motion();
            pattern = t.pattern();
        }
        PictureKind::B => {
            let t = match read_btype(br) {
                Some(v) => v,
                None => return false,
            };
            intra = t.intra;
            quant = t.quant;
            has_forward = t.forward;
            has_backward = t.backward;
            pattern = t.pattern;
        }
    }

    if intra {
        if !frame_pred_frame_dct && br.bit().is_none() {
            return false;
        }
        if quant {
            q = match read_q(br, q_scale_type) {
                Some(v) => v,
                None => return false,
            };
        }
        *pmv = [[[0i32; 2]; 2]; 2];
        for bi in 0..6 {
            let comp = if bi < 4 {
                0
            } else if bi == 4 {
                1
            } else {
                2
            };
            let block =
                match decode_block_intra(br, q, comp, last_dc, &INTRA_MATRIX, intra_dc_precision) {
                    Some(v) => v,
                    None => return false,
                };
            store_block(recon, bi, mx, my, &block, &[0f32; 64], true);
        }
        return true;
    }

    let zero_mv = kind == PictureKind::P && !has_forward && pattern;
    let motion_type = if !frame_pred_frame_dct && !zero_mv {
        match br.bits(2) {
            Some(v @ (MT_FIELD | MT_FRAME)) => v,
            _ => return false,
        }
    } else {
        MT_FRAME
    };
    if pattern && !frame_pred_frame_dct && br.bit().is_none() {
        return false;
    }
    if quant {
        q = match read_q(br, q_scale_type) {
            Some(v) => v,
            None => return false,
        };
    }

    let mut fwd_mode = None;
    if has_forward {
        fwd_mode = match read_mode(br, motion_type, f_code, 0, pmv) {
            Some(v) => Some(v),
            None => return false,
        };
    } else if zero_mv {
        fwd_mode = Some(PredMode::Frame { dx: 0, dy: 0 });
        pmv[0] = [[0, 0]; 2];
    }
    let mut bwd_mode = None;
    if has_backward {
        bwd_mode = match read_mode(br, motion_type, f_code, 1, pmv) {
            Some(v) => Some(v),
            None => return false,
        };
    }

    let mut cbp = 0u32;
    if pattern {
        cbp = match read_cbp(br) {
            Some(v) if v != 0 => v,
            _ => return false,
        };
    }

    let fpred = match (fwd_mode, forward) {
        (Some(mode), Some(reference)) => Some(pred_mb(reference, mode, mx, my)),
        _ => None,
    };
    let bpred = match (bwd_mode, backward) {
        (Some(mode), Some(reference)) => Some(pred_mb(reference, mode, mx, my)),
        _ => None,
    };
    for bi in 0..6 {
        let pred = match (&fpred, &bpred) {
            (Some(a), Some(b)) => average_pred(&a[bi], &b[bi]),
            (Some(a), None) => a[bi],
            (None, Some(b)) => b[bi],
            (None, None) => [128f32; 64],
        };
        if cbp & (1 << (5 - bi)) == 0 {
            store_block(recon, bi, mx, my, &pred, &[128f32; 64], false);
            continue;
        }
        let block = match decode_block_non(br, q, &NON_INTRA_MATRIX) {
            Some(v) => v,
            None => return false,
        };
        store_block(recon, bi, mx, my, &pred, &block, false);
    }
    true
}

fn read_q(br: &mut BitReader, q_scale_type: u32) -> Option<u32> {
    let q = br.bits(5)?;
    Some(if q_scale_type == 1 {
        nonlinear_q(q)
    } else {
        q.max(1)
    })
}

/// 動きベクトルを読み、全画素精度の [`PredMode`] にする。
fn read_mode(
    br: &mut BitReader,
    motion_type: u32,
    f_code: u32,
    dir: usize,
    pmv: &mut [[[i32; 2]; 2]; 2],
) -> Option<PredMode> {
    let last = &mut pmv[dir];
    match motion_type {
        MT_FRAME => {
            let x = read_motion(br, f_code, last[0][0])?;
            let y = read_motion(br, f_code, last[0][1])?;
            last[0] = [x, y];
            last[1] = [x, y];
            Some(PredMode::Frame {
                dx: x / 2,
                dy: y / 2,
            })
        }
        MT_FIELD => {
            let mut dx = [0i32; 2];
            let mut dy = [0i32; 2];
            let mut select = [0u8; 2];
            for f in 0..2 {
                select[f] = br.bit()? as u8;
                let x = read_motion(br, f_code, last[f][0])?;
                let y = read_motion(br, f_code, last[f][1] >> 1)?;
                last[f] = [x, y * 2];
                dx[f] = x / 2;
                dy[f] = y / 2;
            }
            Some(PredMode::Field { dx, dy, select })
        }
        _ => None,
    }
}

fn store_block(
    recon: &mut Yuv420,
    bi: usize,
    mx: usize,
    my: usize,
    pred: &[f32; 64],
    res: &[f32; 64],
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
                pred[v * 8 + u]
            } else {
                pred[v * 8 + u] + res[v * 8 + u] - 128.0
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

fn copy_mb(recon: &mut Yuv420, reference: Option<&Yuv420>, mx: usize, my: usize) {
    if let Some(r) = reference {
        recon.copy_mb_from(r, mx, my);
    } else {
        fill_mb(recon, mx, my, 128);
    }
}

fn fill_mb(recon: &mut Yuv420, mx: usize, my: usize, v: u8) {
    let (x, y) = (mx * 16, my * 16);
    for row in 0..16 {
        let d = (y + row) * recon.width + x;
        recon.y[d..d + 16].fill(v);
    }
    let (cx, cy) = (mx * 8, my * 8);
    let cw = recon.cw();
    for row in 0..8 {
        let d = (cy + row) * cw + cx;
        recon.cb[d..d + 8].fill(v);
        recon.cr[d..d + 8].fill(v);
    }
}

fn conceal_row(
    recon: &mut Yuv420,
    reference: Option<&Yuv420>,
    from: usize,
    my: usize,
    concealment: bool,
    stats: &mut DecodeStats,
) {
    let mbw = recon.width / 16;
    if concealment {
        for mx in from..mbw {
            copy_mb(recon, reference, mx, my);
        }
    }
    stats.concealed_mbs += (mbw - from) as u32;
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

fn decode_block_intra(
    br: &mut BitReader,
    q: u32,
    comp: usize,
    last_dc: &mut [i32; 3],
    matrix: &[u8; 64],
    precision: u32,
) -> Option<[f32; 64]> {
    let diff = read_dc_diff(br, comp != 0)?;
    let dc = last_dc[comp] + diff;
    last_dc[comp] = dc;
    let mut coef = [0i32; 64];
    coef[0] = dc * (1 << (3 - precision.min(3)));
    let mut mismatch = coef[0] ^ 1;
    let mut i: i32 = 0;
    loop {
        match read_rl(br)? {
            Rl::Eob => break,
            Rl::Escape => {
                let run = br.bits(6)? as i32 + 1;
                let level = br.sbits(12)?;
                i += run;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                let v = dequant_intra(level, q, matrix[idx] as u32);
                coef[idx] = v;
                mismatch ^= v;
            }
            Rl::Level { run, level } => {
                i += run as i32 + 1;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                let v = dequant_intra(level, q, matrix[idx] as u32);
                coef[idx] = v;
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
    Some(px)
}

fn decode_block_non(br: &mut BitReader, q: u32, matrix: &[u8; 64]) -> Option<[f32; 64]> {
    let mut coef = [0i32; 64];
    let mut mismatch = 1i32;
    let mut i: i32 = -1;
    if br.peek(1)? == 1 {
        // 最初の係数が ±1 の特殊な符号
        br.skip(1);
        let sign = br.bit()?;
        let mut v = (3 * q as i32 * matrix[0] as i32) >> 5;
        if sign == 1 {
            v = -v;
        }
        coef[0] = v;
        mismatch ^= v;
        i = 0;
    }
    loop {
        match read_rl(br)? {
            Rl::Eob => break,
            Rl::Escape => {
                let run = br.bits(6)? as i32 + 1;
                let level = br.sbits(12)?;
                i += run;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                let v = dequant_non(level, q, matrix[idx] as u32);
                coef[idx] = v;
                mismatch ^= v;
            }
            Rl::Level { run, level } => {
                i += run as i32 + 1;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                let v = dequant_non(level, q, matrix[idx] as u32);
                coef[idx] = v;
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
    Some(px)
}
