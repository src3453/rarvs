//! Microphone and sound track in one, for hosts that hand over their mixed
//! sound. (The Garry's Mod module has its own, since it changes the sound of
//! several streams on its way out.)

use crate::mic::{Mic, MicInput, MicParams};
use rarvs_fx::audio::{AudioEnvironment, AudioProcessor};
use rarvs_fx::params::AudioParams;

pub type Track = (AudioParams, AudioEnvironment);

pub struct Sound {
    rate: u32,
    mic: Mic,
    params: MicParams,
    track: Option<Track>,
    tape: Option<AudioProcessor>,
    work: Vec<f32>,
}

impl Sound {
    pub fn new() -> Self {
        let params = MicParams::default();
        Self { rate: 0, mic: Mic::new(params, 48000.0, 0x7a9e), params, track: None, tape: None, work: Vec::new() }
    }

    pub fn set_mic(&mut self, params: MicParams) {
        self.params = params;
        self.mic.set_params(params);
    }

    /// The sound track of the tape; None leaves the microphone alone.
    pub fn set_track(&mut self, track: Option<Track>) {
        // Starting the tape again for nothing would be heard as a small gap.
        if format!("{track:?}") != format!("{:?}", self.track) {
            self.track = track;
            self.thread_tape();
        }
    }

    fn thread_tape(&mut self) {
        self.tape = self
            .track
            .as_ref()
            .filter(|_| self.rate > 0)
            .map(|(p, env)| AudioProcessor::new(&AudioParams { mono: true, ..p.clone() }, env, self.rate));
    }

    /// Replaces interleaved samples by what the camcorder records of them. The
    /// result is mono, on the first two channels.
    pub fn process(&mut self, samples: &mut [f32], channels: usize, rate: u32, mut input: MicInput) {
        if channels == 0 || rate == 0 {
            return;
        }
        if rate != self.rate {
            self.rate = rate;
            self.mic = Mic::new(self.params, rate as f32, 0x7a9e);
            self.thread_tape();
        }
        self.work.clear();
        for frame in samples.chunks_exact(channels) {
            // Left and right are averaged; centre and surround join at half level.
            let mono = if channels == 1 { frame[0] } else { 0.5 * frame.iter().sum::<f32>() };
            let v = self.mic.process(if mono.is_finite() { mono.clamp(-4.0, 4.0) } else { 0.0 }, &input);
            input.bump = 0.0;
            self.work.extend([v, v]);
        }
        if let Some(tape) = &mut self.tape {
            tape.process(&mut self.work);
        }
        for (frame, new) in samples.chunks_exact_mut(channels).zip(self.work.chunks_exact(2)) {
            frame.iter_mut().enumerate().for_each(|(c, v)| *v = new.get(c).copied().unwrap_or(0.0));
        }
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self::new()
    }
}
