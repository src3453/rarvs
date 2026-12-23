//! デッキ本体の動作音。素材と粒の合成は `rarvs-decksound` のものを使う。
//!
//! `DeckSound` は「入れたらそのまま再生が始まる」アプリの操作に合わせて単発を並べるので、
//! 挿入・装填・早巻きが別々の操作になるこのデッキでは、単発の並べ方だけを自前で持つ。

use rarvs_decksound::SAMPLE_RATE;
use rarvs_decksound::assets::{Assets, Shot};
use rarvs_decksound::grain::GrainPlayer;
use rarvs_decksound::layers::{Layers, Motion};

const SHOT_GAIN: f32 = 0.5;
const WIND_GAIN: f32 = 0.8;

pub struct MechanismSound {
    layers: Layers,
    wind: GrainPlayer,
    wind_level: f32,
    voices: Vec<(Shot, usize)>,
    clunk: usize,
}

impl MechanismSound {
    pub fn new() -> Self {
        let a = Assets::get();
        Self {
            layers: Layers::new(&a.loops, 0x5EED),
            wind: GrainPlayer::new(a.loops.search.clone(), 0x31D),
            wind_level: 0.0,
            voices: Vec::with_capacity(8),
            clunk: 0,
        }
    }

    pub fn play(&mut self, shot: Shot) {
        if self.voices.len() < 8 {
            self.voices.push((shot, 0));
        }
    }

    /// 動作の切り替え (ソレノイドとギア)
    pub fn clunk(&mut self) {
        self.clunk = (self.clunk + 1) % Shot::CLUNKS.len();
        self.play(Shot::CLUNKS[self.clunk]);
    }

    /// `wind` は早巻きの勢い (0..1)。テープはドラムから離れているので、リールの音だけが鳴る
    pub fn render(&mut self, motion: &Motion, wind: f32, out: &mut [f32]) {
        out.fill(0.0);
        self.layers.render(motion, out);
        let ease = 1.0 - (-1.0 / (0.05 * SAMPLE_RATE as f32)).exp();
        for o in out.iter_mut() {
            self.wind_level += (wind - self.wind_level) * ease;
            if self.wind_level > 1e-4 {
                *o += WIND_GAIN * self.wind_level.sqrt() * self.wind.next(0.55 + 0.95 * self.wind_level);
            }
        }
        let shots = &Assets::get().shots;
        self.voices.retain_mut(|(shot, at)| {
            let s = &shots[*shot as usize][*at..];
            out.iter_mut().zip(s).for_each(|(o, s)| *o += SHOT_GAIN * s);
            *at += out.len();
            s.len() > out.len()
        });
        out.iter_mut().for_each(|o| *o = o.clamp(-1.0, 1.0));
    }
}
