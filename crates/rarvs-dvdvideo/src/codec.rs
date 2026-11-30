//! DVD-Video が許す映像コーデック (MPEG-2 / MPEG-1) の切り替え。

use crate::params::DvdVideoParams;
use rarvs_mpeg1 as m1;
use rarvs_mpeg2 as m2;
use rarvs_mpeg2::{CodecFormat, PictureKind, Yuv420};
use serde::{Deserialize, Serialize};

/// DVD-Video の映像コーデック。
///
/// MPEG-1 は 352×240 (NTSC) / 352×288 (PAL)、4:3、1.856 Mbps 以下。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DvdVideoCodec {
    #[default]
    Mpeg2,
    Mpeg1,
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub q: u32,
    pub intra: bool,
    pub kind: PictureKind,
    pub temporal: u32,
    pub gop_pos: u32,
    pub recon: Yuv420,
    pub bits: u64,
}

impl From<m2::EncodedFrame> for Encoded {
    fn from(e: m2::EncodedFrame) -> Self {
        Self {
            data: e.data,
            q: e.q,
            intra: e.intra,
            kind: e.kind,
            temporal: e.temporal,
            gop_pos: e.gop_pos,
            recon: e.recon,
            bits: e.bits,
        }
    }
}

impl From<m1::EncodedFrame> for Encoded {
    fn from(e: m1::EncodedFrame) -> Self {
        Self {
            data: e.data,
            q: e.q,
            intra: e.intra,
            kind: e.kind,
            temporal: e.temporal,
            gop_pos: e.gop_pos,
            recon: e.recon,
            bits: e.bits,
        }
    }
}

pub struct Decoded {
    pub yuv: Yuv420,
    pub kind: PictureKind,
    pub q: u32,
    pub concealed_mbs: u32,
    pub errors: u32,
}

impl From<m2::DecodedFrame> for Decoded {
    fn from(d: m2::DecodedFrame) -> Self {
        Self {
            yuv: d.yuv,
            kind: d.kind,
            q: d.q,
            concealed_mbs: d.stats.concealed_mbs,
            errors: d.stats.errors,
        }
    }
}

impl From<m1::DecodedFrame> for Decoded {
    fn from(d: m1::DecodedFrame) -> Self {
        Self {
            yuv: d.yuv,
            kind: d.kind,
            q: d.q,
            concealed_mbs: d.stats.concealed_mbs,
            errors: d.stats.errors,
        }
    }
}

pub enum Encoder {
    Mpeg2(m2::Encoder),
    Mpeg1(m1::Encoder),
}

impl Encoder {
    pub fn new(format: CodecFormat, video: DvdVideoCodec) -> Self {
        match video {
            DvdVideoCodec::Mpeg2 => Self::Mpeg2(m2::Encoder::new(format)),
            DvdVideoCodec::Mpeg1 => Self::Mpeg1(m1::Encoder::new(format)),
        }
    }

    pub fn is_mpeg2(&self) -> bool {
        matches!(self, Self::Mpeg2(_))
    }

    pub fn next_kind(&self, p: &DvdVideoParams) -> PictureKind {
        match self {
            Self::Mpeg2(e) => e.next_kind(&m2::EncodeParams::from(p)),
            Self::Mpeg1(e) => e.next_kind(&mpeg1_params(p)),
        }
    }

    pub fn reference(&self) -> Option<&Yuv420> {
        match self {
            Self::Mpeg2(e) => e.reference(),
            Self::Mpeg1(e) => e.reference(),
        }
    }

    pub fn push(&mut self, src: &Yuv420, p: &DvdVideoParams) -> Vec<Encoded> {
        match self {
            Self::Mpeg2(e) => e
                .push(src, &m2::EncodeParams::from(p))
                .into_iter()
                .map(Into::into)
                .collect(),
            Self::Mpeg1(e) => e
                .push(src, &mpeg1_params(p))
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }

    pub fn push_with_vectors(
        &mut self,
        src: &Yuv420,
        p: &DvdVideoParams,
        vectors: Option<&[m2::MotionVector]>,
    ) -> Vec<Encoded> {
        match self {
            Self::Mpeg2(e) => e
                .push_with_vectors(src, &m2::EncodeParams::from(p), vectors)
                .into_iter()
                .map(Into::into)
                .collect(),
            Self::Mpeg1(e) => e
                .push(src, &mpeg1_params(p))
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }

    pub fn motion_vectors(&self, src: &Yuv420, search: u32) -> Option<Vec<m2::MotionVector>> {
        match self {
            Self::Mpeg2(e) => e.motion_vectors(src, search),
            Self::Mpeg1(_) => None,
        }
    }
}

pub enum Decoder {
    Mpeg2(m2::Decoder),
    Mpeg1(m1::Decoder),
}

impl Decoder {
    pub fn new(format: CodecFormat, video: DvdVideoCodec) -> Self {
        match video {
            DvdVideoCodec::Mpeg2 => Self::Mpeg2(m2::Decoder::new(format)),
            DvdVideoCodec::Mpeg1 => Self::Mpeg1(m1::Decoder::new(format)),
        }
    }

    pub fn decode(&mut self, stream: &[u8], concealment: bool) -> Option<Decoded> {
        match self {
            Self::Mpeg2(d) => d.decode(stream, concealment).map(Into::into),
            Self::Mpeg1(d) => d.decode(stream, concealment).map(Into::into),
        }
    }
}

fn mpeg1_params(p: &DvdVideoParams) -> m1::EncodeParams {
    m1::EncodeParams {
        bitrate_kbps: p.bitrate_kbps.min(1856.0),
        gop_frames: p.gop_frames,
        motion_search: p.motion_search,
        b_frames: p.b_frames,
        rate_control: p.rate_control,
        fixed_q: p.fixed_q(),
    }
}
