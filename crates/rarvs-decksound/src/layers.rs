//! 連続音の 3 つの層 (ドラム・走行・サーチ) を、テープの速さに合わせて混ぜる。

use crate::grain::{GrainPlayer, GrainTable};
use crate::SAMPLE_RATE;
use std::sync::Arc;

/// 音量と速さをならす時定数 [秒]
const SMOOTH_S: f32 = 0.02;
/// ドラムが回り始め、止まるまでの時定数 [秒]
const SPIN_S: f32 = 0.3;
/// サーチ音を録音したときのテープの速さ
const SEARCH_SPEED: f32 = 9.0;
/// サーチ音に対する音量。同じ録音の中での走行音とサーチ音の差 (約 11 dB) を目安にした
const DRUM_GAIN: f32 = 0.3;
const PLAY_GAIN: f32 = 0.35;

/// ある時点のデッキの動き
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// ドラムが回っているか (停止とカセットなし以外)
    pub drum: bool,
    /// テープの速さ。1 が通常再生、負が逆向き
    pub velocity: f32,
    /// ドラムの回転数 [回/秒]
    pub drum_hz: f32,
    /// 1 フィールドのライン数と、隣り合うトラックのずれ α [H]
    pub field_lines: f32,
    pub track_shift: f32,
}

impl Motion {
    pub const STOPPED: Self =
        Self { drum: false, velocity: 0.0, drum_hz: 30.0 / 1.001, field_lines: 262.5, track_shift: 1.5 };
}

/// 層ごとの音量と読み出しの速さ
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mix {
    pub drum: (f32, f32),
    pub play: f32,
    pub search: (f32, f32),
}

pub fn mix(m: &Motion, drum_source_hz: f32) -> Mix {
    let v = m.velocity.abs();
    let on = m.drum as u8 as f32;
    let x = ((v - 1.5) / 2.5).clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
    // サーチ中も再生した水平同期の周波数を保つよう、ドラムの回転数が補正される
    let servo = m.field_lines / (m.field_lines - m.track_shift * (m.velocity - 1.0));
    let ratio = v / SEARCH_SPEED;
    Mix {
        drum: (on, m.drum_hz / drum_source_hz * servo),
        play: on * v.min(1.0) * x.cos(),
        search: (on * x.sin() * ratio.powf(0.3).clamp(0.6, 1.25), ratio.sqrt().clamp(0.6, 1.5)),
    }
}

/// 連続音の素材
#[derive(Clone, Debug)]
pub struct LoopSet {
    pub drum: Arc<GrainTable>,
    /// ドラムの素材を録音したデッキの回転数 [回/秒]
    pub drum_hz: f32,
    pub play: Arc<GrainTable>,
    pub search: Arc<GrainTable>,
}

#[derive(Clone, Debug)]
pub struct Layers {
    drum_hz: f32,
    drum: GrainPlayer,
    play: GrainPlayer,
    search: GrainPlayer,
    now: Mix,
    spin: f32,
}

impl Layers {
    pub fn new(set: &LoopSet, seed: u64) -> Self {
        Self {
            drum_hz: set.drum_hz,
            drum: GrainPlayer::new(set.drum.clone(), seed),
            play: GrainPlayer::new(set.play.clone(), seed ^ 1),
            search: GrainPlayer::new(set.search.clone(), seed ^ 2),
            now: mix(&Motion::STOPPED, set.drum_hz),
            spin: 0.0,
        }
    }

    /// `out` に足し込む
    pub fn render(&mut self, m: &Motion, out: &mut [f32]) {
        let to = mix(m, self.drum_hz);
        let step = |tau: f32| 1.0 - (-1.0 / (tau * SAMPLE_RATE as f32)).exp();
        let (fast, slow) = (step(SMOOTH_S), step(SPIN_S));
        let ease = |from: &mut f32, to: f32, k: f32| *from += (to - *from) * k;
        for o in out {
            let n = &mut self.now;
            ease(&mut n.drum.1, to.drum.1, fast);
            ease(&mut n.play, to.play, fast);
            ease(&mut n.search.0, to.search.0, fast);
            ease(&mut n.search.1, to.search.1, fast);
            ease(&mut self.spin, to.drum.0, slow);
            // 回り始めと止まり際は、音程も回転数に従う
            let drum = self.drum.next(n.drum.1 * self.spin.max(0.05)) * self.spin;
            *o += DRUM_GAIN * drum + PLAY_GAIN * self.play.next(1.0) * n.play + self.search.next(n.search.1) * n.search.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grain::GrainParams;

    fn at(velocity: f32) -> Mix {
        mix(&Motion { drum: true, velocity, ..Motion::STOPPED }, 30.0 / 1.001)
    }

    #[test]
    fn layers_follow_the_tape_speed() {
        assert_eq!(mix(&Motion::STOPPED, 29.97).drum.0, 0.0);
        let still = at(0.0);
        assert_eq!((still.drum.0, still.play, still.search.0), (1.0, 0.0, 0.0));
        let play = at(1.0);
        assert_eq!((play.play, play.search.0), (1.0, 0.0));
        assert!((play.drum.1 - 1.0).abs() < 1e-3);
        let (cue, review) = (at(9.0), at(-9.0));
        assert!(cue.play < 1e-3 && cue.search.0 > 0.9);
        assert!((cue.search.1 - 1.0).abs() < 1e-3);
        assert!((1.04..1.06).contains(&cue.drum.1), "{}", cue.drum.1);
        assert!((0.93..0.96).contains(&review.drum.1), "{}", review.drum.1);
        // PAL の素材を NTSC の回転数で読む
        assert!((mix(&Motion { drum: true, velocity: 1.0, ..Motion::STOPPED }, 25.0).drum.1 - 1.1988).abs() < 1e-3);
    }

    /// 滑らかな素材なら、速さがどう変わっても出力の隣り合う差は小さいまま
    #[test]
    fn speed_changes_do_not_click() {
        let tone = |hz: f32| {
            let s = (0..SAMPLE_RATE as usize * 5).map(|i| 0.2 * (std::f32::consts::TAU * (i as f32 * hz / 48e3).fract()).sin()).collect();
            Arc::new(GrainTable::new(s, GrainParams::default()).unwrap())
        };
        let set = LoopSet { drum: tone(89.91), drum_hz: 29.97, play: tone(149.85), search: tone(209.79) };
        let mut l = Layers::new(&set, 5);
        let mut out = vec![];
        for (drum, velocity) in [(false, 0.0), (true, 1.0), (true, 9.0), (true, -9.0), (true, 0.0), (true, 21.0), (false, 0.0)] {
            let mut block = vec![0.0; SAMPLE_RATE as usize * 2];
            l.render(&Motion { drum, velocity, ..Motion::STOPPED }, &mut block);
            out.extend(block);
        }
        let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.03, "段差 {step}");
        assert!(out.iter().all(|v| v.abs() < 0.7));
        assert!(out[out.len() - 100..].iter().all(|v| v.abs() < 0.01), "停止しても音が残る");
    }
}
