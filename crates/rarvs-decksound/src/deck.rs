//! デッキの状態から、連続音と単発の音を作る。
//!
//! 操作の種類ではなく前の状態との差で単発を鳴らすので、端での自動スチルのようにデッキが自分で動作を変えたときも鳴る。

use crate::SAMPLE_RATE;
use crate::assets::{Assets, Shot};
use crate::layers::{Layers, Motion};
use crate::lowpass::LowPass;
use rarvs_core::rng::Rng;
use std::sync::Arc;

/// 音量をならす時定数 [秒] (100 ms でほぼ消える)
const GAIN_S: f32 = 0.02;
/// 途中でやめた単発を消す時間 [秒]
const CUT_S: f32 = 0.05;
/// サーチ音に対する単発の音量
const SHOT_GAIN: f32 = 0.5;
/// 同時に鳴らせる単発の数
const VOICES: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mechanism {
    /// カセットが入っていない
    Empty,
    /// テープはカセットに戻っている
    Stop,
    /// 装填が終わるのを待っている
    Loading,
    Play,
    Still,
    Cue,
    Review,
}

impl Mechanism {
    /// テープがドラムに巻かれている
    pub fn threaded(self) -> bool {
        !matches!(self, Self::Empty | Self::Stop | Self::Loading)
    }
}

/// ある時点のデッキの状態
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckState {
    pub mechanism: Mechanism,
    /// 入っているカセット。動画を開くたびに変わる番号で、`Empty` では使わない
    pub tape: u32,
    pub motion: Motion,
    /// 音量。VHS の経路から外れているときなどは 0
    pub gain: f32,
    /// これより高い音を抑える [Hz]。0 なら掛けない
    pub low_pass: f32,
}

impl DeckState {
    pub const EMPTY: Self = Self { mechanism: Mechanism::Empty, tape: 0, motion: Motion::STOPPED, gain: 0.0, low_pass: 0.0 };
}

/// 状態の変化で起こる音
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    None,
    Clunk,
    /// 鳴っている装填音などを打ち切る
    Cut,
    /// 順に鳴らす
    Steps(Steps),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Steps {
    shots: [Option<Shot>; 4],
}

impl Steps {
    fn new(shots: &[Shot]) -> Self {
        let mut s = Self::default();
        s.shots.iter_mut().zip(shots).for_each(|(a, b)| *a = Some(*b));
        s
    }

    fn seconds(&self) -> f32 {
        self.shots.iter().flatten().map(|s| s.seconds()).sum()
    }
}

fn change(from: &DeckState, to: &DeckState) -> Change {
    use Mechanism::*;
    use Shot::*;
    let (a, b) = (from.mechanism, to.mechanism);
    if a != Empty && b != Empty && from.tape == to.tape {
        return match (a, b) {
            _ if a == b => Change::None,
            (Loading, _) => Change::Cut,
            (Stop, _) => Change::Steps(Steps::new(&[Load])),
            (_, Stop) => Change::Steps(Steps::new(&[Unload])),
            _ => Change::Clunk,
        };
    }
    Change::Steps(match (a, b) {
        (Empty, Empty) => return Change::None,
        (Empty, _) => Steps::new(&[Insert, Load]),
        (_, Empty) if a.threaded() => Steps::new(&[Unload, Eject]),
        (_, Empty) => Steps::new(&[Eject]),
        _ if a.threaded() => Steps::new(&[Unload, Eject, Insert, Load]),
        _ => Steps::new(&[Eject, Insert, Load]),
    })
}

/// `from` から `to` に移るとき、単発を鳴らし終えるまでの時間 [秒]
pub fn seconds_to_settle(from: &DeckState, to: &DeckState) -> f32 {
    match change(from, to) {
        Change::Steps(s) => s.seconds(),
        _ => 0.0,
    }
}

#[derive(Clone, Copy, Debug)]
struct Voice {
    shot: Shot,
    at: usize,
    /// 順に鳴らしている音 (終わったら次へ進む)
    step: bool,
    /// 打ち切っている途中の音量
    fade: Option<f32>,
}

pub struct DeckSound {
    layers: Layers,
    shots: [Arc<[f32]>; Shot::ALL.len()],
    rng: Rng,
    last_clunk: usize,
    state: DeckState,
    gain: f32,
    low_pass: LowPass,
    /// 鳴らしているものを含む、残りの手順
    steps: Steps,
    voices: [Option<Voice>; VOICES],
}

impl DeckSound {
    pub fn new(assets: &Assets, seed: u64) -> Self {
        Self {
            layers: Layers::new(&assets.loops, seed),
            shots: assets.shots.clone(),
            rng: Rng::new(seed ^ 0xC1),
            last_clunk: 0,
            state: DeckState::EMPTY,
            gain: 0.0,
            low_pass: LowPass::default(),
            steps: Steps::default(),
            voices: [None; VOICES],
        }
    }

    pub fn set_state(&mut self, to: DeckState) {
        let audible = self.state.gain > 0.0 && to.gain > 0.0;
        match change(&self.state, &to) {
            Change::None => {}
            Change::Clunk if audible && self.steps.shots[0].is_none() => {
                // 同じ音を続けない
                let n = Shot::CLUNKS.len();
                self.last_clunk = (self.last_clunk + 1 + (self.rng.uniform() * (n - 1) as f32) as usize) % n;
                self.start(Shot::CLUNKS[self.last_clunk], false);
            }
            // テープを巻いている途中 (待たせない設定) の切り替えは、装填音に任せる
            Change::Clunk => {}
            Change::Cut => self.cut(),
            Change::Steps(s) => {
                self.cut();
                if audible {
                    self.steps = s;
                    self.start(s.shots[0].unwrap(), true);
                }
            }
        }
        self.state = to;
    }

    fn cut(&mut self) {
        self.steps = Steps::default();
        for v in self.voices.iter_mut().flatten().filter(|v| v.step) {
            v.step = false;
            v.fade = Some(1.0);
        }
    }

    fn start(&mut self, shot: Shot, step: bool) {
        // 空きがなければ、最も進んだものを置き換える
        let slot = self
            .voices
            .iter_mut()
            .max_by_key(|v| match v {
                None => usize::MAX,
                Some(v) if v.step => 0,
                Some(v) => v.at + 1,
            })
            .unwrap();
        *slot = Some(Voice { shot, at: 0, step, fade: None });
    }

    /// 単発の手順に合わせた動き: テープを巻き始めてからドラムが回り、巻き終えてから走る
    fn motion(&self) -> Motion {
        let m = self.state.motion;
        let drum = m.drum || self.state.mechanism == Mechanism::Loading;
        match self.steps.shots {
            _ if !drum => m,
            [Some(Shot::Load), ..] => Motion { drum, velocity: 0.0, ..m },
            [Some(_), ..] => Motion { drum: false, velocity: 0.0, ..m },
            _ => Motion { drum, ..m },
        }
    }

    /// `out` を 48 kHz モノラルで埋める。メモリの確保もロックもしない。
    /// 単発の続きは呼び出しの区切りで始まるので、短い区切りで呼ぶ
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        self.layers.render(&self.motion(), out);
        let mut next = false;
        for slot in &mut self.voices {
            let Some(v) = slot else { continue };
            let samples = &self.shots[v.shot as usize];
            for (o, s) in out.iter_mut().zip(&samples[v.at..]) {
                let fade = v.fade.unwrap_or(1.0);
                *o += SHOT_GAIN * fade * s;
                if let Some(f) = &mut v.fade {
                    *f = (*f - 1.0 / (CUT_S * SAMPLE_RATE as f32)).max(0.0);
                }
            }
            v.at += out.len();
            if v.at >= samples.len() || v.fade == Some(0.0) {
                next |= v.step;
                *slot = None;
            }
        }
        if next {
            let [_, rest @ ..] = self.steps.shots;
            self.steps.shots = [rest[0], rest[1], rest[2], None];
            if let Some(s) = rest[0] {
                self.start(s, true);
            }
        }
        self.low_pass.process(self.state.low_pass, out);
        let k = 1.0 - (-1.0 / (GAIN_S * SAMPLE_RATE as f32)).exp();
        for o in out {
            self.gain += (self.state.gain - self.gain) * k;
            *o = (*o * self.gain).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mechanism::*;
    use Shot::*;

    fn state(mechanism: Mechanism, tape: u32) -> DeckState {
        let velocity = match mechanism {
            Play => 1.0,
            Cue => 9.0,
            Review => -9.0,
            _ => 0.0,
        };
        DeckState { mechanism, tape, motion: Motion { drum: mechanism.threaded(), velocity, ..Motion::STOPPED }, gain: 1.0, low_pass: 0.0 }
    }

    /// 「動作と音」の表
    #[test]
    fn changes_match_the_design() {
        let steps = |s: &[Shot]| Change::Steps(Steps::new(s));
        let table = [
            // 開く・差し替える・取り出す
            ((Empty, 0), (Loading, 1), steps(&[Insert, Load])),
            ((Empty, 0), (Play, 1), steps(&[Insert, Load])),
            ((Play, 1), (Loading, 2), steps(&[Unload, Eject, Insert, Load])),
            ((Still, 1), (Play, 2), steps(&[Unload, Eject, Insert, Load])),
            ((Stop, 1), (Loading, 2), steps(&[Eject, Insert, Load])),
            ((Loading, 1), (Loading, 2), steps(&[Eject, Insert, Load])),
            ((Play, 1), (Empty, 0), steps(&[Unload, Eject])),
            ((Stop, 1), (Empty, 0), steps(&[Eject])),
            ((Loading, 1), (Empty, 0), steps(&[Eject])),
            ((Empty, 0), (Empty, 0), Change::None),
            // 停止と停止から
            ((Cue, 1), (Stop, 1), steps(&[Unload])),
            ((Stop, 1), (Loading, 1), steps(&[Load])),
            ((Stop, 1), (Play, 1), steps(&[Load])),
            ((Loading, 1), (Stop, 1), Change::Cut),
            ((Loading, 1), (Play, 1), Change::Cut),
            // 動作の切り替え
            ((Play, 1), (Cue, 1), Change::Clunk),
            ((Cue, 1), (Still, 1), Change::Clunk),
            ((Still, 1), (Play, 1), Change::Clunk),
            ((Play, 1), (Play, 1), Change::None),
        ];
        for ((a, s), (b, t), want) in table {
            assert_eq!(change(&state(a, s), &state(b, t)), want, "{a:?} → {b:?}");
        }
        let wait = |a, b| seconds_to_settle(&a, &b);
        assert!(wait(state(Stop, 1), state(Loading, 1)) <= 1.51);
        assert!(wait(state(Empty, 0), state(Loading, 1)) <= 3.02);
        assert!(wait(state(Play, 1), state(Loading, 2)) <= 5.53);
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(d: &mut DeckSound, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0; (SAMPLE_RATE as f32 * seconds) as usize];
        out.chunks_mut(64).for_each(|b| d.render(b));
        assert!(out.iter().all(|v| v.abs() < 0.95));
        out
    }

    #[test]
    fn follows_the_deck_without_exceeding_the_range() {
        let mut d = DeckSound::new(Assets::get(), 1);
        // 単発が終わって落ち着いた後の 1 秒の音量
        let mut settled = |s: DeckState| {
            d.set_state(s);
            let out = run(&mut d, 5.0);
            rms(&out[SAMPLE_RATE as usize * 4..])
        };
        assert_eq!(settled(DeckState::EMPTY), 0.0);
        let play = settled(state(Play, 1));
        let (cue, still, stop) = (settled(state(Cue, 1)), settled(state(Still, 1)), settled(state(Stop, 1)));
        assert!(cue > 1.5 * play && play > still && still > 100.0 * stop, "{play} {cue} {still} {stop}");
        assert!(settled(DeckState { gain: 0.0, ..state(Play, 1) }) < 1e-5);
    }

    /// ローパスは連続音にも単発にも掛かる
    #[test]
    fn low_pass_dulls_everything() {
        // 2 サンプルの差で、高い音の強さを見る
        let high = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
        for (from, to, seconds) in [(Play, Play, 2.0), (Cue, Cue, 2.0), (Empty, Loading, 3.0)] {
            let sound = |low_pass| {
                let mut d = DeckSound::new(Assets::get(), 1);
                d.set_state(DeckState { low_pass, ..state(from, 1) });
                d.set_state(DeckState { low_pass, ..state(to, 1) });
                run(&mut d, seconds)
            };
            let (a, b) = (sound(0.0), sound(800.0));
            println!("{to:?}: 全体 {:.1} dB、高い音 {:.1} dB", 20.0 * (rms(&b) / rms(&a)).log10(), 20.0 * (high(&b) / high(&a)).log10());
            assert!(high(&b) < 0.3 * high(&a) && rms(&b) > 0.05 * rms(&a), "{to:?}");
        }
    }

    #[test]
    fn swaps_the_tape_in_order_and_spins_the_drum_only_while_loading() {
        let mut d = DeckSound::new(Assets::get(), 1);
        d.set_state(state(Play, 1));
        d.set_state(state(Loading, 2));
        let mut seen = vec![];
        for _ in 0..6 * SAMPLE_RATE / 64 {
            let now = d.steps.shots[0];
            if seen.last() != Some(&now) {
                seen.push(now);
            }
            assert_eq!(d.motion().drum, matches!(now, None | Some(Load)), "{now:?}");
            assert_eq!(d.motion().velocity, 0.0);
            d.render(&mut [0.0; 64]);
        }
        assert_eq!(seen, [Some(Unload), Some(Eject), Some(Insert), Some(Load), None]);
        d.set_state(state(Play, 2));
        assert_eq!(d.motion().velocity, 1.0);
        assert!(d.voices.iter().all(|v| v.is_none()), "待ち終わった後は何も鳴らない");
    }

    #[test]
    fn cutting_the_wait_short_fades_the_shot() {
        let mut d = DeckSound::new(Assets::get(), 1);
        d.set_state(state(Stop, 1));
        d.set_state(state(Loading, 1));
        d.set_state(DeckState { gain: 0.0, ..DeckState::EMPTY });
        // 音の出ないときの変化では始まらない
        assert!(d.steps.shots[0].is_none());
        d.set_state(state(Stop, 1));
        d.set_state(state(Loading, 1));
        run(&mut d, 0.3);
        d.set_state(state(Play, 1));
        assert_eq!(d.motion().velocity, 1.0);
        run(&mut d, 0.06);
        assert!(d.voices.iter().all(|v| v.is_none()));
    }

    #[test]
    fn many_mode_changes_do_not_run_out_of_voices() {
        let mut d = DeckSound::new(Assets::get(), 1);
        for i in 0..200 {
            d.set_state(state([Play, Still, Stop, Cue][i % 4], (i / 7) as u32));
            run(&mut d, 0.01);
        }
    }
}
