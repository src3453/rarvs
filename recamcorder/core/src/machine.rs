//! What the picture goes through: the tape, or one of the disc players that
//! take its place when the parameters switch them on (as in the RARVS app).

use rarvs_core::video::{RgbFrame, RgbaFrame, VideoFrame};
use rarvs_dvdvideo::{DvdFormat, DvdSim};
use rarvs_ld::{LdFormat, LdSim};
use rarvs_ntsc::{Params, Pipeline};
use rarvs_vcd::{VcdFormat, VcdSim};

enum Disc {
    Laser(Box<LdSim>),
    Dvd(Box<DvdSim>),
    Vcd(Box<VcdSim>),
}

/// Which player the parameters ask for, in the app's order of precedence.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Laser,
    Dvd,
    Vcd,
}

fn wanted(p: &Params) -> Option<Kind> {
    match () {
        _ if p.ld.enabled => Some(Kind::Laser),
        _ if p.dvd.enabled => Some(Kind::Dvd),
        _ if p.vcd.enabled => Some(Kind::Vcd),
        _ => None,
    }
}

pub struct Machine {
    pipeline: Pipeline,
    disc: Option<Disc>,
    field: u64,
    input: VideoFrame,
    output: RgbaFrame,
}

impl Machine {
    pub fn new(params: Params) -> Self {
        let disc = open(&params);
        Self { pipeline: Pipeline::new(params), disc, field: 0, input: VideoFrame::new(1, 1), output: RgbaFrame::new(1, 1) }
    }

    pub fn set_params(&mut self, params: Params) {
        let old = self.pipeline.params();
        // The codecs of a disc cannot change while it plays: put in a new one.
        let same = wanted(old) == wanted(&params)
            && std::ptr::eq(old.tv(), params.tv())
            && old.ld == params.ld
            && old.dvd == params.dvd
            && old.vcd == params.vcd;
        if !same {
            self.disc = open(&params);
            self.field = 0;
        }
        self.pipeline.set_params(params);
    }

    pub fn field_rate(&self) -> f32 {
        self.pipeline.standard().field_rate
    }

    pub fn process_field(&mut self, input: &RgbFrame) -> &RgbaFrame {
        let Some(disc) = &mut self.disc else { return self.pipeline.process_field(input) };
        let p = self.pipeline.params();
        let (w, h) = p.tv().image_size();
        let resized;
        let input = if (input.width, input.height) == (w, h) {
            input
        } else {
            resized = input.resized(w, h);
            &resized
        };
        if (self.input.width, self.input.height) != (w, h) {
            self.input = VideoFrame::new(w, h);
        }
        for (o, s) in self.input.data.iter_mut().zip(&input.data) {
            *o = *s as f32 / 255.0;
        }
        let (parity, frame) = ((self.field & 1) as u8, self.field / 2);
        self.field += 1;
        let out = match disc {
            Disc::Laser(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.process(&self.input, parity, frame, &p.ld, p.seed)
            }
            Disc::Dvd(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.process(&self.input, parity, frame, &p.dvd, p.seed, p.dvd.output)
            }
            Disc::Vcd(sim) => sim.process(&self.input, parity, frame, &p.vcd, p.seed),
        };
        if (self.output.width, self.output.height) != (out.width, out.height) {
            self.output = RgbaFrame::new(out.width, out.height);
        }
        for (o, s) in self.output.data.chunks_exact_mut(4).zip(out.data.chunks_exact(3)) {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            o.copy_from_slice(&[byte(s[0]), byte(s[1]), byte(s[2]), 255]);
        }
        &self.output
    }
}

fn open(p: &Params) -> Option<Disc> {
    let tv = p.tv();
    let (active_width, frame_lines) = tv.image_size();
    let pal = tv.is_pal();
    let (field_rate_num, field_rate_den) = if pal { (50, 1) } else { (60_000, 1001) };
    Some(match wanted(p)? {
        Kind::Laser => {
            Disc::Laser(Box::new(LdSim::new(LdFormat { active_width, frame_lines, field_rate_num, field_rate_den, pal })))
        }
        Kind::Dvd => {
            Disc::Dvd(Box::new(DvdSim::new(DvdFormat { active_width, frame_lines, field_rate: tv.field_rate, pal })))
        }
        Kind::Vcd => {
            Disc::Vcd(Box::new(VcdSim::new(VcdFormat { active_width, frame_lines, field_rate_num, field_rate_den, pal })))
        }
    })
}
