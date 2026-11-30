//! MPEG-1 の復号 (I/P/B、フレーム動き補償、半画素精度)。
//! 壊れたビットストリームでも次のスライスから再同期する。

use super::encode::{average_pred, pred_mb};
use super::vlc::*;
use super::{CodecFormat, PictureKind, Yuv420};
use rarvs_core::dct::{ZIGZAG, idct};
use rarvs_mpeg2::bits::{BitReader, find_start_codes};
use rarvs_mpeg2::{INTRA_MATRIX, NON_INTRA_MATRIX};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    pub concealed_mbs: u32,
    pub errors: u32,
}

pub struct DecodedFrame {
    pub yuv: Yuv420,
    pub intra: bool,
    pub kind: PictureKind,
    pub q: u32,
    pub stats: DecodeStats,
}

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
        let mut f_code_f = 1u32;
        let mut f_code_b = 1u32;
        let mut full_pel_f = false;
        let mut full_pel_b = false;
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
                    f_code_f = 1;
                    f_code_b = 1;
                    full_pel_f = false;
                    full_pel_b = false;
                    if kind != PictureKind::I {
                        full_pel_f = br.bit()? != 0;
                        f_code_f = br.bits(3)?.max(1);
                    }
                    if kind == PictureKind::B {
                        full_pel_b = br.bit()? != 0;
                        f_code_b = br.bits(3)?.max(1);
                    }
                    have_picture = true;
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
                                f_code_f,
                                f_code_b,
                                full_pel_f,
                                full_pel_b,
                                concealment,
                                &mut q,
                                &mut stats,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        let yuv = recon?;
        if concealment {
            let missing = rows.iter().filter(|r| !**r).count() as u32;
            stats.concealed_mbs += missing * f.mb_width() as u32;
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

#[allow(clippy::too_many_arguments)]
fn decode_slice(
    data: &[u8],
    my: usize,
    recon: &mut Yuv420,
    forward: Option<&Yuv420>,
    backward: Option<&Yuv420>,
    kind: PictureKind,
    f_code_f: u32,
    f_code_b: u32,
    full_pel_f: bool,
    full_pel_b: bool,
    concealment: bool,
    q: &mut u32,
    stats: &mut DecodeStats,
) -> bool {
    let mbw = recon.width / 16;
    let mut br = BitReader::new(data);
    *q = match br.bits(5) {
        Some(v) if v != 0 => v,
        _ => {
            stats.errors += 1;
            return false;
        }
    };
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
    let mut pmv = [[0i32; 2]; 2];

    while mb_x < mbw {
        let mut skipped = 0u32;
        let mut got = false;
        loop {
            match read_addr_code(&mut br) {
                Some(35) => return true,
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
            stats.errors += 1;
            conceal_row(recon, forward.or(backward), mb_x, my, concealment, stats);
            return false;
        }
        for _ in 0..skipped {
            if mb_x >= mbw {
                break;
            }
            match kind {
                PictureKind::I => stats.errors += 1,
                PictureKind::P => {
                    copy_mb(recon, forward, mb_x, my);
                    pmv[0] = [0, 0];
                }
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
            f_code_f,
            f_code_b,
            full_pel_f,
            full_pel_b,
            mb_x,
            my,
            &mut last_dc,
            &mut pmv,
            q,
        );
        if !ok {
            stats.errors += 1;
            conceal_row(recon, forward.or(backward), mb_x, my, concealment, stats);
            return false;
        }
        mb_x += 1;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn decode_mb(
    br: &mut BitReader,
    recon: &mut Yuv420,
    forward: Option<&Yuv420>,
    backward: Option<&Yuv420>,
    kind: PictureKind,
    f_code_f: u32,
    f_code_b: u32,
    full_pel_f: bool,
    full_pel_b: bool,
    mx: usize,
    my: usize,
    last_dc: &mut [i32; 3],
    pmv: &mut [[i32; 2]; 2],
    q: &mut u32,
) -> bool {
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
        if quant {
            *q = match read_q(br) {
                Some(v) => v,
                None => return false,
            };
        }
        *pmv = [[0, 0]; 2];
        for bi in 0..6 {
            let comp = if bi < 4 {
                0
            } else if bi == 4 {
                1
            } else {
                2
            };
            let block = match decode_block_intra(br, *q, comp, last_dc) {
                Some(v) => v,
                None => return false,
            };
            store_block(recon, bi, mx, my, &block, &[0f32; 64], true);
        }
        return true;
    }

    let zero_mv = kind == PictureKind::P && !has_forward && pattern;
    if quant {
        *q = match read_q(br) {
            Some(v) => v,
            None => return false,
        };
    }

    let mut fwd = None;
    if has_forward {
        let x = match read_motion(br, f_code_f, pmv[0][0]) {
            Some(v) => v,
            None => return false,
        };
        let y = match read_motion(br, f_code_f, pmv[0][1]) {
            Some(v) => v,
            None => return false,
        };
        pmv[0] = [x, y];
        let (x, y) = if full_pel_f { (2 * x, 2 * y) } else { (x, y) };
        fwd = Some((x, y));
    } else if zero_mv {
        pmv[0] = [0, 0];
        fwd = Some((0, 0));
    }
    let mut bwd = None;
    if has_backward {
        let x = match read_motion(br, f_code_b, pmv[1][0]) {
            Some(v) => v,
            None => return false,
        };
        let y = match read_motion(br, f_code_b, pmv[1][1]) {
            Some(v) => v,
            None => return false,
        };
        pmv[1] = [x, y];
        let (x, y) = if full_pel_b { (2 * x, 2 * y) } else { (x, y) };
        bwd = Some((x, y));
    }

    let mut cbp = 0u32;
    if pattern {
        cbp = match read_cbp(br) {
            Some(v) if v != 0 => v,
            _ => return false,
        };
    }

    let fpred = match (fwd, forward) {
        (Some((dx, dy)), Some(reference)) => Some(pred_mb(reference, dx, dy, mx, my)),
        _ => None,
    };
    let bpred = match (bwd, backward) {
        (Some((dx, dy)), Some(reference)) => Some(pred_mb(reference, dx, dy, mx, my)),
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
        let block = match decode_block_non(br, *q) {
            Some(v) => v,
            None => return false,
        };
        store_block(recon, bi, mx, my, &pred, &block, false);
    }
    true
}

fn read_q(br: &mut BitReader) -> Option<u32> {
    Some(br.bits(5)?.max(1))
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

fn decode_block_intra(
    br: &mut BitReader,
    q: u32,
    comp: usize,
    last_dc: &mut [i32; 3],
) -> Option<[f32; 64]> {
    let diff = read_dc_diff(br, comp != 0)?;
    let dc = last_dc[comp] + diff;
    last_dc[comp] = dc;
    let mut coef = [0i32; 64];
    coef[0] = dc * 8;
    let mut i: i32 = 0;
    loop {
        match read_rl(br)? {
            Rl::Eob => break,
            Rl::Escape => {
                let run = br.bits(6)? as i32 + 1;
                let level = read_escape_level(br)?;
                i += run;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                coef[idx] = dequant_intra(level, q, INTRA_MATRIX[idx] as u32);
            }
            Rl::Level { run, level } => {
                i += run as i32 + 1;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                coef[idx] = dequant_intra(level, q, INTRA_MATRIX[idx] as u32);
            }
        }
    }
    Some(idct_pixels(coef))
}

fn decode_block_non(br: &mut BitReader, q: u32) -> Option<[f32; 64]> {
    let mut coef = [0i32; 64];
    let mut i: i32 = -1;
    if br.peek(1)? == 1 {
        // 先頭係数 ±1 の 2 bit 特殊符号
        br.skip(1);
        let sign = br.bit()?;
        let mut v = (3 * q as i32 * NON_INTRA_MATRIX[0] as i32) >> 5;
        if sign == 1 {
            v = -v;
        }
        coef[0] = v;
        i = 0;
    }
    loop {
        match read_rl(br)? {
            Rl::Eob => break,
            Rl::Escape => {
                let run = br.bits(6)? as i32 + 1;
                let level = read_escape_level(br)?;
                i += run;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                coef[idx] = dequant_non(level, q, NON_INTRA_MATRIX[idx] as u32);
            }
            Rl::Level { run, level } => {
                i += run as i32 + 1;
                if !(0..64).contains(&i) {
                    return None;
                }
                let idx = ZIGZAG[i as usize];
                coef[idx] = dequant_non(level, q, NON_INTRA_MATRIX[idx] as u32);
            }
        }
    }
    Some(idct_pixels(coef))
}

fn idct_pixels(coef: [i32; 64]) -> [f32; 64] {
    let f: [f32; 64] = coef.map(|v| v as f32);
    let mut px = idct(&f);
    for v in px.iter_mut() {
        *v = (*v + 128.0).round().clamp(0.0, 255.0);
    }
    px
}

fn copy_mb(recon: &mut Yuv420, reference: Option<&Yuv420>, mx: usize, my: usize) {
    if let Some(src) = reference {
        recon.copy_mb_from(src, mx, my);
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
