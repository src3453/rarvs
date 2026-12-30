//! LaserDisc プレイヤーのシミュレーション。
//!
//! 入力の RGB フレームをコンポジット信号に符号化し、VBI を書き、FM 記録・再生、
//! 欠陥、DOC、TBE、TBC、受像機まで通す。音声は作らない。

use crate::disc::Disc;
use crate::format::{LdFormat, time_code};
use crate::params::LdParams;
use crate::signal::{SignalPath, SignalStats};
use crate::vbi;
use rarvs_composite::decoder::{Decoder, ReceiverSignals};
use rarvs_composite::encoder::encode_field_full;
use rarvs_composite::field::Field;
use rarvs_composite::params::{CableParams, DecoderParams, EncoderParams, SignalParams, VbiParams};
use rarvs_composite::timing::Standard;
use rarvs_core::video::{RgbaFrame, VideoFrame};
use std::sync::LazyLock;

static NO_VBI: LazyLock<VbiParams> = LazyLock::new(|| VbiParams {
    enabled: false,
    ..VbiParams::default()
});

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LdStats {
    pub cav_picture: u32,
    pub clv_hours: u8,
    pub clv_minutes: u8,
    pub clv_seconds: u8,
    pub clv_frame: u8,
    pub chapter: u8,
    pub frame: u64,
    pub radius_mm: f32,
    pub dropouts: u32,
    pub doc_events: u32,
    pub tbe_peak_us: f32,
}

pub struct LdSim {
    format: LdFormat,
    field: Field,
    decoder: Decoder,
    receiver: DecoderParams,
    cable: CableParams,
    rgba: RgbaFrame,
    out: VideoFrame,
    disc: Option<Disc>,
    disc_key: Option<(LdParams, u64)>,
    signal: SignalPath,
    signal_key: crate::params::LdChannelParams,
    last: SignalStats,
    last_plan: crate::disc::Plan,
    stats: LdStats,
}

impl LdSim {
    pub fn new(format: LdFormat) -> Self {
        let s = format.std();
        let (aw, fl) = format.image_size();
        debug_assert_eq!((aw, fl), s.image_size());
        let p = LdParams::default();
        Self {
            format,
            field: Field::new(s),
            decoder: Decoder::new(s),
            receiver: DecoderParams::default(),
            cable: CableParams::default(),
            rgba: RgbaFrame::new(aw, fl),
            out: VideoFrame::new(aw, fl),
            disc: None,
            disc_key: None,
            signal: SignalPath::new(s, &p.channel),
            signal_key: p.channel,
            last: SignalStats::default(),
            last_plan: crate::disc::Plan::default(),
            stats: LdStats::default(),
        }
    }

    pub fn set_decoder_params(&mut self, dec: &DecoderParams) {
        self.receiver = dec.clone();
    }

    /// 受像機までの AV ケーブルのノイズを反映する
    pub fn set_cable_params(&mut self, cable: &CableParams) {
        self.cable = *cable;
    }

    fn std(&self) -> &'static Standard {
        self.format.std()
    }

    /// 1 フィールドぶん再生する。返す画像はフレーム全体。
    pub fn process(
        &mut self,
        input: &VideoFrame,
        parity: u8,
        frame: u64,
        p: &LdParams,
        seed: u64,
    ) -> &VideoFrame {
        let (aw, h) = self.format.image_size();
        assert_eq!((input.width, input.height), (aw, h));
        let key = (p.clone(), seed);
        if self.disc_key.as_ref() != Some(&key) {
            self.disc = Some(Disc::new(p, self.format.pal, seed));
            self.disc_key = Some(key);
        }
        if self.signal_key != p.channel {
            self.signal = SignalPath::new(self.std(), &p.channel);
            self.signal_key = p.channel.clone();
        }
        let s = self.std();
        self.field.set_index(2 * frame + parity as u64);
        encode_field_full(
            input,
            &mut self.field,
            &EncoderParams::default(),
            &SignalParams::default(),
            &NO_VBI,
            seed,
        );
        vbi::write_field(s, &mut self.field, frame, parity, &p.disc);
        let plan = self.disc.as_ref().unwrap().plan(frame, parity, p);
        self.last = self
            .signal
            .process(&mut self.field, &plan, &p.channel, seed);
        self.last_plan = plan;
        rarvs_composite::cable::process(&mut self.field, &self.cable, seed);
        self.decoder
            .decode_field(&self.field, &self.receiver, false, &mut self.rgba);
        rgba_to_video(&self.rgba, &mut self.out);

        let t = time_code(frame, self.format.pal);
        self.stats = LdStats {
            cav_picture: p
                .disc
                .start_picture
                .max(1)
                .saturating_add(frame as u32)
                .min(79_999),
            clv_hours: t.hours,
            clv_minutes: t.minutes,
            clv_seconds: t.seconds,
            clv_frame: t.frame,
            chapter: p.disc.chapter.min(79),
            frame,
            radius_mm: self.last_plan.radius_mm,
            dropouts: self.last_plan.events.len() as u32,
            doc_events: self.last.doc_events,
            tbe_peak_us: self.last.tbe_peak_us,
        };
        &self.out
    }

    /// スコープ表示用のコンポジット信号。
    pub fn composite(&self) -> &Field {
        &self.field
    }

    /// 受像機の中の Y・C・Pb・Pr (波形表示用)
    pub fn receiver_signals(&self) -> Option<ReceiverSignals> {
        self.decoder.signals()
    }

    pub fn stats(&self) -> LdStats {
        self.stats
    }
}

fn rgba_to_video(src: &RgbaFrame, out: &mut VideoFrame) {
    if out.width != src.width || out.height != src.height {
        *out = VideoFrame::new(src.width, src.height);
    }
    for (o, px) in out.data.chunks_exact_mut(3).zip(src.data.chunks_exact(4)) {
        o[0] = px[0] as f32 / 255.0;
        o[1] = px[1] as f32 / 255.0;
        o[2] = px[2] as f32 / 255.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{LdDefectParams, LdDiscType};

    fn frame(w: usize, h: usize) -> VideoFrame {
        let mut f = VideoFrame::new(w, h);
        f.data.fill(0.5);
        f
    }

    #[test]
    fn cav_picture_advance() {
        let mut sim = LdSim::new(LdFormat::ntsc(754));
        let f = frame(754, 480);
        let p = LdParams::default();
        sim.process(&f, 0, 0, &p, 1);
        assert_eq!(sim.stats().cav_picture, 1);
        sim.process(&f, 0, 1, &p, 1);
        assert_eq!(sim.stats().cav_picture, 2);
    }

    #[test]
    fn clv_time_30_frames() {
        let mut sim = LdSim::new(LdFormat::ntsc(754));
        let f = frame(754, 480);
        let mut p = LdParams::default();
        p.disc.disc_type = LdDiscType::Clv;
        sim.process(&f, 0, 30, &p, 1);
        let st = sim.stats();
        assert_eq!((st.clv_seconds, st.clv_frame), (1, 0));
    }

    #[test]
    fn pal_clean() {
        let mut sim = LdSim::new(LdFormat::pal(922));
        let f = frame(922, 576);
        let p = LdParams::default();
        sim.process(&f, 0, 0, &p, 1);
        let out = sim.process(&f, 1, 0, &p, 1);
        assert_eq!((out.width, out.height), (922, 576));
        assert!(sim.stats().radius_mm > 54.0 && sim.stats().radius_mm < 56.0);
        assert!(sim.stats().tbe_peak_us > 0.0);
    }

    #[test]
    fn clv_vertical_edge_straight_with_tbc() {
        let mut p = LdParams::default();
        p.disc.disc_type = LdDiscType::Clv;
        p.defects = LdDefectParams {
            pinholes: 0,
            dust: 0,
            ..Default::default()
        };
        p.channel.cnr_db = 60.0;
        let mut f = VideoFrame::new(754, 480);
        for y in 0..480 {
            for x in 0..754 {
                let v = if x == 300 || x == 301 { 1.0 } else { 0.0 };
                for c in 0..3 {
                    f.data[(y * 754 + x) * 3 + c] = v;
                }
            }
        }
        let run = |tbc: bool, scale: f32| {
            let mut q = p.clone();
            q.channel.tbc = tbc;
            q.channel.tbe_scale = scale;
            let mut sim = LdSim::new(LdFormat::ntsc(754));
            sim.process(&f, 0, 100, &q, 1);
            sim.process(&f, 1, 100, &q, 1);
            let out = sim.process(&f, 0, 101, &q, 1);
            let edge = |y: usize| -> Option<f32> {
                let row = &out.data[y * 754 * 3..(y + 1) * 754 * 3];
                (1..754)
                    .find(|&x| {
                        let a = row[(x - 1) * 3];
                        let b = row[x * 3];
                        a < 0.5 && b >= 0.5
                    })
                    .map(|x| x as f32)
            };
            let e: Vec<f32> = (40..440).step_by(2).filter_map(edge).collect();
            let mean = e.iter().sum::<f32>() / e.len() as f32;
            let sd =
                (e.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / e.len() as f32).sqrt();
            (sd, e.len())
        };
        let (off, noff) = run(false, 1.0);
        let (on, non) = run(true, 1.0);
        let (zero, _) = run(false, 0.0);
        assert!(noff > 50 && non > 50);
        assert!(zero < 1.0, "tbe=0 sd {zero}");
        assert!(off > 5.0, "tbc off sd {off}");
        assert!(on < 1.0, "tbc on sd {on}");
    }

    #[test]
    fn defects_visible() {
        let mut p = LdParams::default();
        p.defects = LdDefectParams {
            pinholes: 5000,
            dust: 5000,
            rot_areas: 1,
            rot_severity: 1.0,
            ..Default::default()
        };
        let f = frame(754, 480);
        let mut sim = LdSim::new(LdFormat::ntsc(754));
        let mut clean = LdSim::new(LdFormat::ntsc(754));
        let mut found = false;
        let mut diff = 0.0f32;
        for n in 0..12u64 {
            let a = sim.process(&f, 0, n, &p, 5).data.clone();
            let b = clean
                .process(&f, 0, n, &LdParams::default(), 5)
                .data
                .clone();
            diff += a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>();
            if sim.stats().dropouts > 0 {
                found = true;
                break;
            }
        }
        assert!(found);
        assert!(diff > 0.0);
    }
}
