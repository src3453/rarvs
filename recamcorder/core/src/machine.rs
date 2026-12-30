//! What the picture goes through: the tape, or one of the disc players that
//! take its place when the parameters switch them on (as in the RARVS app).

use rarvs_core::video::{RgbFrame, RgbaFrame, VideoFrame};
use crate::shock::Shock;
use rarvs_ced::{CedFormat, CedSim};
use rarvs_dvdvideo::{DvdFormat, DvdSim};
use rarvs_ld::{LdFormat, LdSim};
use rarvs_ntsc::{Params, Pipeline};
use rarvs_vcd::{VcdFormat, VcdSim};

enum Disc {
    Laser(Box<LdSim>),
    Ced(Box<CedSim>),
    Dvd(Box<DvdSim>),
    Vcd(Box<VcdSim>),
}

/// Which player the parameters ask for, in the app's order of precedence.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Laser,
    Ced,
    Dvd,
    Vcd,
}

fn wanted(p: &Params) -> Option<Kind> {
    match () {
        _ if p.ld.enabled => Some(Kind::Laser),
        _ if p.ced.enabled => Some(Kind::Ced),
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
    /// The parameters without the disturbance of a hit, while there is one.
    calm: Option<Params>,
    shock: Shock,
}

impl Machine {
    pub fn new(params: Params) -> Self {
        let disc = open(&params);
        Self {
            shock: Shock::new(params.seed),
            pipeline: Pipeline::new(params),
            disc,
            field: 0,
            input: VideoFrame::new(1, 1),
            output: RgbaFrame::new(1, 1),
            calm: None,
        }
    }

    pub fn set_params(&mut self, params: Params) {
        if self.calm.take().is_some() {
            self.pipeline.set_tracking(Vec::new());
        }
        let old = self.pipeline.params();
        // The codecs of a disc cannot change while it plays: put in a new one.
        let same = wanted(old) == wanted(&params)
            && std::ptr::eq(old.tv(), params.tv())
            && old.ld == params.ld
            && old.ced == params.ced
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

    /// The camcorder was hit, 0..1; `time` is a factor for how long that shows.
    /// Only a tape that runs is disturbed.
    pub fn hit(&mut self, strength: f32, time: f32) {
        if self.disc.is_none() && self.pipeline.params().tape.enabled {
            self.shock.hit(strength, time);
        }
    }

    fn disturb(&mut self) {
        if self.shock.active() {
            let tv = self.pipeline.standard();
            let calm = self.calm.take().unwrap_or_else(|| self.pipeline.params().clone());
            let (params, signal) = self.shock.disturb(&calm, tv.raster_lines, 1.0 / tv.field_rate);
            self.pipeline.set_params(params);
            self.pipeline.set_tracking(signal);
            self.calm = Some(calm);
        } else if let Some(calm) = self.calm.take() {
            self.pipeline.set_params(calm);
            self.pipeline.set_tracking(Vec::new());
        }
    }

    pub fn process_field(&mut self, input: &RgbFrame) -> &RgbaFrame {
        self.disturb();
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
                sim.set_cable_params(&p.cable);
                sim.process(&self.input, parity, frame, &p.ld, p.seed)
            }
            Disc::Ced(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.set_cable_params(&p.cable);
                sim.process(&self.input, parity, frame, &p.ced, p.seed)
            }
            Disc::Dvd(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.set_cable_params(&p.cable);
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
        Kind::Ced => Disc::Ced(Box::new(CedSim::new(if pal { CedFormat::pal() } else { CedFormat::ntsc() }))),
        Kind::Dvd => {
            Disc::Dvd(Box::new(DvdSim::new(DvdFormat { active_width, frame_lines, field_rate: tv.field_rate, pal })))
        }
        Kind::Vcd => {
            Disc::Vcd(Box::new(VcdSim::new(VcdFormat { active_width, frame_lines, field_rate_num, field_rate_den, pal })))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params;

    /// Mean difference from the same tape without a hit, for each field.
    fn differences(format: u32, strength: f32, time: f32, fields: usize) -> Vec<f32> {
        let params = params::effective(&format!(r#"{{"format_index":{format}}}"#), "").unwrap();
        let (w, h) = params.tv().image_size();
        let mut picture = RgbFrame::new(w, h);
        let (mut calm, mut hit) = (Machine::new(params.clone()), Machine::new(params));
        (0..fields)
            .map(|i| {
                // It moves: a digital tape hides what is lost behind the last frame.
                for (at, p) in picture.data.chunks_exact_mut(3).enumerate() {
                    let (x, y) = (at % w + i / 2 * 6, at / w);
                    p.copy_from_slice(&[(x * 2 % 200) as u8 + 20, (y * 200 / h) as u8 + 20, 90]);
                }
                if i == 4 {
                    hit.hit(strength, time);
                }
                let (a, b) = (calm.process_field(&picture), hit.process_field(&picture));
                let sum: u64 = a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b) as u64).sum();
                sum as f32 / a.data.len() as f32
            })
            .collect()
    }

    #[test]
    fn a_hit_disturbs_every_kind_of_tape_and_dies_away() {
        for format in [0, 5, 6, 8, 12] {
            let hard = differences(format, 1.0, 1.0, 180);
            let light = differences(format, 0.2, 1.0, 12);
            let most = |d: &[f32]| d[4..12].iter().cloned().fold(0.0, f32::max);
            assert_eq!(hard[..4], [0.0; 4], "{format}");
            assert!(most(&hard) > 3.0 && most(&hard) > 1.3 * most(&light) && most(&light) > 0.0, "{format}: {hard:?} {light:?}");
            let rest = hard[170..].iter().cloned().fold(0.0, f32::max);
            assert!(rest < 0.25 * most(&hard), "{format}: {rest} of {}", most(&hard));
        }
    }

    #[test]
    fn a_hit_lasts_as_long_as_set() {
        let fields = |time: f32| {
            let mut machine = Machine::new(params::effective("{}", "").unwrap());
            machine.hit(1.0, time);
            let picture = RgbFrame::new(1, 1);
            let mut n = 0;
            while machine.shock.active() {
                machine.process_field(&picture);
                n += 1;
            }
            n as f32
        };
        let usual = fields(1.0);
        assert!((85.0..105.0).contains(&usual), "{usual}");
        assert!((fields(2.0) / usual - 2.0).abs() < 0.05 && (fields(0.2) / usual - 0.2).abs() < 0.05);
    }

    #[test]
    fn a_hit_leaves_the_parameters_alone() {
        let params = params::effective("{}", "").unwrap();
        let picture = RgbFrame::new(1, 1);
        let mut machine = Machine::new(params.clone());
        machine.hit(1.0, 1.0);
        machine.process_field(&picture);
        assert!(*machine.pipeline.params() != params);
        // New ones may come in the middle of it.
        let new = Params { dubs: 1, ..params };
        machine.set_params(new.clone());
        for _ in 0..200 {
            machine.process_field(&picture);
        }
        assert!(*machine.pipeline.params() == new && !machine.shock.active() && machine.calm.is_none());
        // Without a tape there is nothing to disturb.
        let mut off = new;
        off.tape.enabled = false;
        machine.set_params(off);
        machine.hit(1.0, 1.0);
        assert!(!machine.shock.active());
    }
}
