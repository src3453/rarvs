//! プレイヤーの映像出力 (VCD の YCbCr 4:2:0 → RGB) と入力の 4:2:0 化。

use crate::{CodecFormat, Yuv420};
use rarvs_core::video::VideoFrame;
use rayon::prelude::*;

/// VCD の復号フレームを `dst` の大きさへ拡大し RGB にする。
pub(crate) fn write(yuv: &Yuv420, dst: &mut VideoFrame) {
    let (dw, dh) = (dst.width, dst.height);
    let (sw, sh) = (yuv.width, yuv.height);
    let (cw, ch) = (yuv.cw(), yuv.ch());
    let sx = sw as f32 / dw as f32;
    let sy = sh as f32 / dh as f32;
    dst.data
        .par_chunks_mut(dw * 3)
        .enumerate()
        .for_each(|(y, row)| {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (sh - 1) as f32);
            for x in 0..dw {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (sw - 1) as f32);
                let luma = bilinear(&yuv.y, sw, sh, fx, fy);
                let cb = bilinear(&yuv.cb, cw, ch, fx * 0.5, fy * 0.5);
                let cr = bilinear(&yuv.cr, cw, ch, fx * 0.5, fy * 0.5);
                let (r, g, b) = yuv_to_rgb(luma, cb, cr);
                row[x * 3] = r;
                row[x * 3 + 1] = g;
                row[x * 3 + 2] = b;
            }
        });
}

/// 入力 RGB (active_width × frame_lines) を VCD の 4:2:0 に縮小する。
pub(crate) fn video_to_yuv(input: &VideoFrame, f: CodecFormat) -> Yuv420 {
    let (w, h) = (f.width, f.height);
    let (aw, ah) = (input.width, input.height);
    let mut yuv = Yuv420::new(w, h);
    let mut u = vec![0f32; w * h];
    let mut v = vec![0f32; w * h];
    let sx = aw as f32 / w as f32;
    let sy = ah as f32 / h as f32;
    yuv.y
        .par_chunks_mut(w)
        .zip(u.par_chunks_mut(w))
        .zip(v.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, ((yr, ur), vr))| {
            let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (ah - 1) as f32);
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (aw - 1) as f32);
                let [r, g, b] = bilinear_rgb(input, fx, fy);
                let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                yr[x] = (16.0 + 219.0 * luma).round().clamp(1.0, 254.0) as u8;
                ur[x] = 128.0 + 224.0 * (b - luma) / 1.772;
                vr[x] = 128.0 + 224.0 * (r - luma) / 1.402;
            }
        });
    let cw = w / 2;
    yuv.cb
        .par_chunks_mut(cw)
        .zip(yuv.cr.par_chunks_mut(cw))
        .enumerate()
        .for_each(|(cy, (cbr, crr))| {
            for cx in 0..cw {
                let mut su = 0.0;
                let mut sv = 0.0;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let i = (cy * 2 + dy) * w + cx * 2 + dx;
                        su += u[i];
                        sv += v[i];
                    }
                }
                cbr[cx] = (su * 0.25).round().clamp(0.0, 255.0) as u8;
                crr[cx] = (sv * 0.25).round().clamp(0.0, 255.0) as u8;
            }
        });
    yuv
}

fn bilinear(plane: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let a = plane[y0 * w + x0] as f32;
    let b = plane[y0 * w + x1] as f32;
    let c = plane[y1 * w + x0] as f32;
    let d = plane[y1 * w + x1] as f32;
    (a + (b - a) * tx) * (1.0 - ty) + (c + (d - c) * tx) * ty
}

fn bilinear_rgb(input: &VideoFrame, x: f32, y: f32) -> [f32; 3] {
    let (w, h) = (input.width, input.height);
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let mut out = [0f32; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let at = |px: usize, py: usize| input.data[(py * w + px) * 3 + c];
        let a = at(x0, y0);
        let b = at(x1, y0);
        let cc = at(x0, y1);
        let d = at(x1, y1);
        *o = (a + (b - a) * tx) * (1.0 - ty) + (cc + (d - cc) * tx) * ty;
    }
    out
}

fn yuv_to_rgb(y: f32, cb: f32, cr: f32) -> (f32, f32, f32) {
    let y = (y - 16.0) * 1.164;
    let cb = cb - 128.0;
    let cr = cr - 128.0;
    let r = (y + 1.596 * cr) * (1.0 / 255.0);
    let g = (y - 0.391 * cb - 0.813 * cr) * (1.0 / 255.0);
    let b = (y + 2.018 * cb) * (1.0 / 255.0);
    (r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
}
