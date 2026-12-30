//! プレイヤーの映像出力 (YCbCr 4:2:0 → DAC → RGB)。

use crate::params::DvdVideoParams;
use crate::{DvdOutput, mpeg2::Yuv420};
use rarvs_composite::RgbaFrame;
use rarvs_composite::component::ComponentOut;
use rarvs_composite::decoder::Decoder as CompositeDecoder;
use rarvs_composite::encoder::encode_field_full;
use rarvs_composite::field::Field;
use rarvs_composite::params::{CableParams, DecoderParams, EncoderParams, SignalParams, VbiParams};
use rarvs_composite::timing::{NTSC, PAL, Standard};
use rarvs_core::video::VideoFrame;
use rayon::prelude::*;

/// プレイヤーの出力を `out` に書く。`dst_w` は受像機側の画像幅。
pub fn write(
    yuv: &Yuv420,
    out: &mut VideoFrame,
    dst_w: usize,
    p: &DvdVideoParams,
    mode: DvdOutput,
) {
    let w = yuv.width;
    let h = yuv.height;
    let cw = yuv.cw();
    let ch = yuv.ch();
    let scale = w as f32 / dst_w as f32;
    let vscale = h as f32 / out.height as f32;
    let dac_step = if mode == DvdOutput::Direct {
        1.0
    } else {
        let bits = p.dac_bits.clamp(4, 10) as i32;
        if bits >= 8 {
            1.0
        } else {
            (1u32 << (8 - bits)) as f32
        }
    };
    out.data
        .par_chunks_mut(dst_w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..dst_w {
                let sx = ((x as f32 + 0.5) * scale - 0.5).clamp(0.0, w as f32 - 1.0);
                let sy = ((y as f32 + 0.5) * vscale - 0.5).clamp(0.0, h as f32 - 1.0);
                let yy = bilinear(&yuv.y, w, h, sx, sy);
                let yy = (yy / dac_step).round() * dac_step;
                let cx = if p.chroma_interpolation {
                    (sx - 0.5) * 0.5
                } else {
                    (sx * 0.5).floor()
                };
                let cy = if p.chroma_interpolation {
                    (sy - 0.5) * 0.5
                } else {
                    (sy * 0.5).floor()
                };
                let cb = if p.chroma_interpolation {
                    bilinear(&yuv.cb, cw, ch, cx, cy)
                } else {
                    nearest(&yuv.cb, cw, ch, cx, cy)
                };
                let cr = if p.chroma_interpolation {
                    bilinear(&yuv.cr, cw, ch, cx, cy)
                } else {
                    nearest(&yuv.cr, cw, ch, cx, cy)
                };
                let cb = (cb / dac_step).round() * dac_step;
                let cr = (cr / dac_step).round() * dac_step;
                let (r, g, b) = yuv_to_rgb(yy, cb, cr);
                let o = x * 3;
                row[o] = r;
                row[o + 1] = g;
                row[o + 2] = b;
            }
        });
}

#[inline]
fn yuv_to_rgb(y: f32, cb: f32, cr: f32) -> (f32, f32, f32) {
    let c = (y - 16.0) * 1.164;
    let d = cb - 128.0;
    let e = cr - 128.0;
    let r = (c + 1.596 * e) / 255.0;
    let g = (c - 0.392 * d - 0.813 * e) / 255.0;
    let b = (c + 2.017 * d) / 255.0;
    (r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
}

fn bilinear(plane: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.clamp(0.0, w as f32 - 1.0);
    let y = y.clamp(0.0, h as f32 - 1.0);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let a = plane[y0 * w + x0] as f32;
    let b = plane[y0 * w + x1] as f32;
    let c = plane[y1 * w + x0] as f32;
    let d = plane[y1 * w + x1] as f32;
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    top + (bot - top) * ty
}

fn nearest(plane: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let x = x.round().clamp(0.0, w as f32 - 1.0) as usize;
    let y = y.round().clamp(0.0, h as f32 - 1.0) as usize;
    plane[y * w + x] as f32
}
/// DVD プレイヤーと受像機のあいだのアナログ接続そのもの。
///
/// プレイヤーの RGB 出力をコンポジット / S 映像 / コンポーネントとして符号化し、
/// `rarvs-composite` の受像機で復調する。フィールドをまたぐ受像機の状態
/// (水平 AFC・バースト PLL・Y/C 分離) はここが保持する。
pub(crate) struct Connection {
    field: Field,
    decoder: CompositeDecoder,
    component: ComponentOut,
    rgba: RgbaFrame,
    enc: EncoderParams,
    signal: SignalParams,
    vbi: VbiParams,
}

impl Connection {
    pub(crate) fn new(pal: bool, mode: DvdOutput) -> Self {
        let std: &'static Standard = if pal { &PAL } else { &NTSC };
        let (width, height) = std.image_size();
        let field = Field::new(std);
        let mut c = Self {
            field,
            decoder: CompositeDecoder::new(std),
            component: ComponentOut::default(),
            rgba: RgbaFrame::new(width, height),
            enc: EncoderParams::default(),
            signal: SignalParams::default(),
            vbi: VbiParams {
                enabled: false,
                ..VbiParams::default()
            },
        };
        c.field
            .set_separate(matches!(mode, DvdOutput::SVideo | DvdOutput::Component));
        c
    }

    pub(crate) fn size(&self) -> (usize, usize) {
        (self.rgba.width, self.rgba.height)
    }

    /// 1 フィールドを接続経路に通し、受像機が描いたフレームを返す。
    pub(crate) fn process(
        &mut self,
        rgb: &VideoFrame,
        parity: u8,
        index: u64,
        mode: DvdOutput,
        dec: &DecoderParams,
        cable: &CableParams,
        seed: u64,
    ) -> &RgbaFrame {
        assert_eq!((rgb.width, rgb.height), (self.rgba.width, self.rgba.height));
        self.field
            .set_separate(matches!(mode, DvdOutput::SVideo | DvdOutput::Component));
        self.field.set_index(index);
        self.field.parity = parity;
        encode_field_full(
            rgb,
            &mut self.field,
            &self.enc,
            &self.signal,
            &self.vbi,
            seed,
        );
        if mode == DvdOutput::Component {
            self.component.process(&mut self.field);
        }
        rarvs_composite::cable::process(&mut self.field, cable, seed);
        let _shown = self
            .decoder
            .decode_field(&self.field, dec, false, &mut self.rgba);
        &self.rgba
    }
}

/// 水平方向だけをリサンプルする (アナログ接続の有効幅とパイプラインの幅を合わせる)。
pub(crate) fn resample_h(src: &VideoFrame, width: usize, out: &mut VideoFrame) {
    assert_eq!(out.width, width);
    assert_eq!(out.height, src.height);
    if src.width == width {
        out.data.copy_from_slice(&src.data);
        return;
    }
    let scale = src.width as f32 / width as f32;
    out.data
        .par_chunks_mut(width * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..width {
                let sx = ((x as f32 + 0.5) * scale - 0.5).clamp(0.0, src.width as f32 - 1.0);
                let x0 = sx.floor() as usize;
                let x1 = (x0 + 1).min(src.width - 1);
                let t = sx - x0 as f32;
                for c in 0..3 {
                    let a = src.data[(y * src.width + x0) * 3 + c];
                    let b = src.data[(y * src.width + x1) * 3 + c];
                    row[x * 3 + c] = a + (b - a) * t;
                }
            }
        });
}

/// 受像機の RGBA をパイプラインの RGB フレームへ戻す。
pub(crate) fn rgba_to_video(src: &RgbaFrame, out: &mut VideoFrame) {
    assert_eq!((src.width, src.height), (out.width, out.height));
    out.data
        .par_chunks_mut(3)
        .zip(src.data.par_chunks(4))
        .for_each(|(o, px)| {
            o[0] = px[0] as f32 / 255.0;
            o[1] = px[1] as f32 / 255.0;
            o[2] = px[2] as f32 / 255.0;
        });
}
