//! Video CD の記録から再生までの経路。

use crate::disc::Disc;
use crate::system::{Muxer, VideoAssembler, demux};
use crate::{CodecFormat, PictureKind, VcdParams, Yuv420};
use rarvs_core::rng::Rng;
use rarvs_core::video::VideoFrame;
use rarvs_mpeg1::{Decoder, EncodeParams, Encoder};

/// 入力 (受像機側) のタイミングと、VCD の映像サイズ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VcdFormat {
    /// パイプラインの有効幅 (例: 754)
    pub active_width: usize,
    /// フレームのライン数 (NTSC 480 / PAL 576)
    pub frame_lines: usize,
    /// フィールド周波数 [Hz]
    pub field_rate_num: u32,
    pub field_rate_den: u32,
    pub pal: bool,
}

impl VcdFormat {
    pub const fn ntsc(active_width: usize) -> Self {
        Self {
            active_width,
            frame_lines: 480,
            field_rate_num: 60_000,
            field_rate_den: 1001,
            pal: false,
        }
    }

    pub const fn pal(active_width: usize) -> Self {
        Self {
            active_width,
            frame_lines: 576,
            field_rate_num: 50,
            field_rate_den: 1,
            pal: true,
        }
    }

    pub const fn image_size(self) -> (usize, usize) {
        (self.active_width, self.frame_lines)
    }

    pub fn frame_rate(self) -> f32 {
        self.field_rate_num as f32 / self.field_rate_den as f32 / 2.0
    }

    fn codec(self) -> CodecFormat {
        let (num, den) = if self.pal { (25, 1) } else { (30000, 1001) };
        CodecFormat {
            width: 352,
            height: self.frame_lines / 2,
            frame_rate: if self.pal { 25 } else { 30 },
            frame_rate_num: num,
            frame_rate_den: den,
            pal: self.pal,
            aspect: (4, 3),
        }
    }
}

/// 直前に再生したフレームの状態。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VcdStats {
    pub bits: u64,
    pub q: u32,
    pub intra: bool,
    pub gop_pos: u32,
    pub read_errors: u32,
    pub lost_mbs: u32,
    pub decode_errors: u32,
    pub sectors: u32,
}

pub struct VcdSim {
    format: VcdFormat,
    codec: CodecFormat,
    encoder: Encoder,
    decoder: Decoder,
    muxer: Muxer,
    assembler: VideoAssembler,
    weave: VideoFrame,
    has_weave: bool,
    last_frame: Option<u64>,
    last_yuv: Option<Yuv420>,
    display: std::collections::VecDeque<Yuv420>,
    out: VideoFrame,
    /// 符号化したピクチャ数 (ディスク誤りの乱数系列)
    pictures: u64,
    /// 符号化順のピクチャ番号 (DTS)
    coded: u64,
    pub stats: VcdStats,
}

impl VcdSim {
    pub fn new(format: VcdFormat) -> Self {
        let codec = format.codec();
        Self {
            format,
            codec,
            encoder: Encoder::new(codec),
            decoder: Decoder::new(codec),
            muxer: Muxer::new(),
            assembler: VideoAssembler::new(),
            weave: VideoFrame::new(format.active_width, format.frame_lines),
            has_weave: false,
            last_frame: None,
            last_yuv: None,
            display: std::collections::VecDeque::new(),
            out: VideoFrame::new(format.active_width, format.frame_lines),
            pictures: 0,
            coded: 0,
            stats: VcdStats::default(),
        }
    }

    /// 1 フィールドぶん再生する。返す画像はフレーム全体。
    pub fn process(
        &mut self,
        input: &VideoFrame,
        parity: u8,
        frame: u64,
        p: &VcdParams,
        seed: u64,
    ) -> &VideoFrame {
        let (aw, h) = self.format.image_size();
        assert_eq!((input.width, input.height), (aw, h));
        if self.has_weave {
            for row in (parity as usize..h).step_by(2) {
                let r = row * aw * 3..(row + 1) * aw * 3;
                self.weave.data[r.clone()].copy_from_slice(&input.data[r]);
            }
        } else {
            self.weave.data.copy_from_slice(&input.data);
            self.has_weave = true;
        }
        let encode_now =
            self.last_frame.is_none() || (parity == 1 && self.last_frame != Some(frame));
        let mut fresh = false;
        if encode_now {
            let src = crate::player::video_to_yuv(&self.weave, self.codec);
            let ep = EncodeParams::from(p);
            let frames = self.encoder.push(&src, &ep);
            let first = frames.first().map(|e| (e.q, e.intra, e.gop_pos));
            let mut bits = 0u64;
            let mut read_errors = 0u32;
            let mut lost = 0u32;
            let mut errors = 0u32;
            let mut sectors = 0u32;
            let mut anchor = None;
            let mut display = Vec::with_capacity(frames.len());
            for encoded in frames {
                bits += encoded.bits;
                // temporal_reference は 1024 で折り返す。入力フレーム番号から絶対表示順へ戻す。
                let base = frame - frame % 1024;
                let mut display_no = base + encoded.temporal as u64;
                if display_no > frame {
                    display_no = display_no.saturating_sub(1024);
                }
                let ticks =
                    90_000 * self.codec.frame_rate_den as u64 / self.codec.frame_rate_num as u64;
                let pts = display_no * ticks;
                let dts = self.coded * ticks;
                self.coded += 1;
                let stream = self.muxer.mux_video(pts, Some(dts), &encoded.data);
                let disc = Disc::sectorize(&stream);
                sectors += disc.sector_count() as u32;
                let mut rng = Rng::derive(seed, self.pictures, 0, STREAM_VCD);
                self.pictures += 1;
                let (read, events) = disc.read_with_errors(&p.disc, &mut rng);
                read_errors += events;
                for packet in demux(&read) {
                    if packet.stream_id != crate::system::VIDEO_ID {
                        continue;
                    }
                    for au in self.assembler.push(&packet.data) {
                        if let Some(d) = self.decoder.decode(&au, p.concealment) {
                            match d.kind {
                                PictureKind::B => display.push(d.yuv),
                                _ => anchor = Some(d.yuv),
                            }
                            lost += d.stats.concealed_mbs;
                            errors += d.stats.errors;
                        }
                    }
                }
                if let Some(au) = self.assembler.flush()
                    && let Some(d) = self.decoder.decode(&au, p.concealment)
                {
                    match d.kind {
                        PictureKind::B => display.push(d.yuv),
                        _ => anchor = Some(d.yuv),
                    }
                    lost += d.stats.concealed_mbs;
                    errors += d.stats.errors;
                }
            }
            if let Some(a) = anchor {
                display.push(a);
            }
            self.display.extend(display);
            if let Some(yuv) = self.display.pop_front() {
                self.last_yuv = Some(yuv);
                fresh = true;
            }
            if let Some((q, intra, gop_pos)) = first {
                self.stats = VcdStats {
                    bits,
                    q,
                    intra,
                    gop_pos,
                    read_errors,
                    lost_mbs: lost,
                    decode_errors: errors,
                    sectors,
                };
            }
            self.last_frame = Some(frame);
        }
        if self.last_yuv.is_some() && (fresh || self.out.width != self.format.active_width) {
            crate::player::write(self.last_yuv.as_ref().unwrap(), &mut self.out);
        }
        &self.out
    }

    pub fn stats(&self) -> VcdStats {
        self.stats
    }
}

const STREAM_VCD: u64 = 0x5643_4456_4944_454f;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiscParams;

    fn scene(w: usize, h: usize, shift: usize) -> VideoFrame {
        let mut f = VideoFrame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let boxed = (x + shift * 3) % 320 < 120 && (y + shift) % 240 < 100;
                let (r, g, b) = if boxed {
                    (0.9, 0.2, 0.1)
                } else {
                    (0.1, 0.6, 0.25)
                };
                f.data[i] = r;
                f.data[i + 1] = g;
                f.data[i + 2] = b;
            }
        }
        f
    }

    #[test]
    fn vcd_sim_runs_and_reorders() {
        let f = VcdFormat::ntsc(352);
        let mut sim = VcdSim::new(f);
        let p = VcdParams::default();
        let src = scene(352, 480, 1);
        let mut last = Vec::new();
        for i in 0..6u64 {
            last = sim.process(&src, (i & 1) as u8, i / 2, &p, 7).data.clone();
        }
        assert_eq!(last.len(), 352 * 480 * 3);
        assert!(
            last.iter().any(|v| (*v - 0.5).abs() > 0.1),
            "replayed frame is flat"
        );
        assert!(sim.stats().bits > 0);
        assert!(sim.stats().sectors > 0);
        assert_eq!(sim.stats().decode_errors, 0);
    }

    #[test]
    fn disc_errors_do_not_panic() {
        let f = VcdFormat::ntsc(352);
        let mut sim = VcdSim::new(f);
        let p = VcdParams {
            disc: DiscParams {
                read_error_rate: 300.0,
                scratch_rate: 30.0,
                scratch_length: 100.0,
                error_correction: false,
                ..DiscParams::default()
            },
            ..VcdParams::default()
        };
        let src = scene(352, 480, 2);
        for i in 0..6u64 {
            let out = sim.process(&src, (i & 1) as u8, i / 2, &p, 11);
            assert_eq!((out.width, out.height), (352, 480));
        }
        assert!(sim.stats().read_errors > 0);
    }
}
