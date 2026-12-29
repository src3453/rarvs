//! 付加音を YM2413 で演奏する。

use std::f64::consts::PI;

use rarvs_jtes::sound::{Features, Note, Pitch, Sound, Voice};

use crate::filter::{Filter, Shape};
use crate::opll::{self, Drum, Opll};

/// 受信機の動きのうち、規格では決まらないもの
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    pub features: Features,
    /// 時間の伸び (1 = 指定した Tu のとおり)
    pub tempo: f64,
    /// F-number の計算に使うサンプルレート [Hz]
    pub fnum_rate: f64,
    /// 音の終わりで余韻を消す
    pub mute: bool,
    /// 音声出力のフィルター
    pub filter: Option<Shape>,
    /// ページを表示してから付加音が始まるまで [ms]
    pub start_delay_ms: f64,
}

impl Profile {
    /// 告示のとおり
    pub const STANDARD: Profile =
        Profile { features: Features::FULL, tempo: 1.0, fnum_rate: opll::RATE, mute: false, filter: None, start_delay_ms: 0.0 };
    /// TU-TX100 の録音から求めた値 (docs/jtes-tuner-simulator.md)
    pub const TU_TX100: Profile = Profile {
        features: Features::TU_TX100,
        tempo: 1.0193,
        fnum_rate: 50_000.0,
        mute: true,
        filter: Some(Shape { zero_hz: 5970.0, pole_hz: 4560.0, q: 0.73, lowpass_hz: 3290.0 }),
        start_delay_ms: 250.0,
    };
}

/// 鳴らし続ける長さの上限 [ms]。ジャンプで終わらない付加音はここで止まる
const LIMIT_MS: u64 = 10 * 60 * 1000;

/// 前の音が残っているときに、次の音の立ち上がりが遅れる時間 [ms]。チップがキーオンで前の音を絞る時間
/// (データシートの DP。0 → −48 dB に 10 ms)
const DAMP_MS: f64 = 10.0;

/// [`Opll::damp`] を余韻の途中から始めるとき、[`DAMP_MS`] だけでは消えきらない分の余裕 [ms]
const DAMP_MARGIN_MS: f64 = 3.0;

/// キーオンの前にキーを離しておくサンプル数
const KEY_OFF_SAMPLES: u64 = 2;

/// 余韻が残っているとみなす時間 [ms] (データシートの RR 0 → −48 dB)
const RELEASE_MS: f64 = 310.0;

/// 同じ時刻では、離すほうを先に行う
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    KeyOff(usize),
    Damp(usize),
    DrumOff(Drum),
    KeyOn { ch: usize, patch: u8, volume: u8, pitch: (u16, u8) },
    DrumOn(Drum, u8),
}

/// 補間に使う前後のサンプル数
const TAPS: usize = 32;
const PHASES: usize = 256;

pub struct Synth {
    opll: Opll,
    profile: Profile,
    /// (チップのサンプル番号, 動作)。時刻の順
    events: Vec<(u64, Action)>,
    next: usize,
    /// 演奏を始めてからのサンプル番号
    clock: u64,
    /// 出力 1 サンプルで進むチップのサンプル数と、今の端数
    step: f64,
    phase: f64,
    history: [f32; TAPS],
    kernel: Vec<[f32; TAPS]>,
    filter: Option<Filter>,
}

impl Synth {
    pub fn new(profile: Profile, output_rate: u32) -> Self {
        let step = opll::RATE / f64::from(output_rate);
        Synth {
            opll: Opll::default(),
            profile,
            events: Vec::new(),
            next: 0,
            clock: 0,
            step,
            phase: 0.0,
            history: [0.0; TAPS],
            kernel: kernel(0.5 / step.max(1.0) * 0.95),
            filter: profile.filter.map(|s| Filter::new(s, f64::from(output_rate))),
        }
    }

    /// 演奏中の音を止める
    pub fn stop(&mut self) {
        self.opll.reset();
        self.events.clear();
        self.next = 0;
    }

    /// `delay_ms` 後に演奏を始める。前の演奏は止める
    pub fn play(&mut self, sound: &Sound, delay_ms: f64) {
        self.stop();
        self.clock = 0;
        self.events = schedule(sound, &self.profile, delay_ms);
    }

    pub fn playing(&self) -> bool {
        self.next < self.events.len()
    }

    fn tick(&mut self) -> f32 {
        while let Some(&(at, action)) = self.events.get(self.next).filter(|e| e.0 <= self.clock) {
            debug_assert!(at <= self.clock);
            match action {
                Action::KeyOff(ch) => self.opll.key_off(ch),
                Action::Damp(ch) => self.opll.damp(ch),
                Action::DrumOff(d) => self.opll.drum_off(d),
                Action::KeyOn { ch, patch, volume, pitch } => self.opll.key_on(ch, patch, volume, pitch),
                Action::DrumOn(d, volume) => self.opll.drum_on(d, volume),
            }
            self.next += 1;
        }
        self.clock += 1;
        self.opll.sample()
    }

    /// 出力レートのモノラルの音を作る
    pub fn render(&mut self, out: &mut [f32]) {
        for o in out {
            self.phase += self.step;
            while self.phase >= 1.0 {
                self.phase -= 1.0;
                self.history.rotate_left(1);
                self.history[TAPS - 1] = self.tick();
            }
            let k = &self.kernel[(self.phase * PHASES as f64) as usize];
            *o = self.history.iter().zip(k).map(|(a, b)| a * b).sum();
            if let Some(f) = &mut self.filter {
                *o = f.next(*o);
            }
        }
    }
}

/// 窓付き sinc。`cutoff` はチップのサンプルレートに対する比
fn kernel(cutoff: f64) -> Vec<[f32; TAPS]> {
    let row = |p: usize| {
        let centre = (TAPS / 2 - 1) as f64 + p as f64 / PHASES as f64;
        let k: [f64; TAPS] = std::array::from_fn(|i| {
            let x = i as f64 - centre;
            let sinc = if x == 0.0 { 2.0 * cutoff } else { (2.0 * PI * cutoff * x).sin() / (PI * x) };
            sinc * (0.5 + 0.5 * (2.0 * PI * x / TAPS as f64).cos())
        });
        let sum: f64 = k.iter().sum();
        k.map(|v| (v / sum) as f32)
    };
    (0..PHASES).map(row).collect()
}

/// 演奏手順を作る。優先順位の高いパートからメロディ部 6 音に割り当て、入りきらないパートは鳴らさない
fn schedule(sound: &Sound, p: &Profile, delay_ms: f64) -> Vec<(u64, Action)> {
    let sample = |ms: f64| (ms.max(0.0) * opll::RATE / 1000.0).round() as u64;
    let mut out = Vec::new();
    let mut melody = 0;
    for (part, notes) in sound.parts.iter().zip(sound.notes_until(LIMIT_MS)) {
        let ch = match part.voice {
            Voice::Melody(_) if melody < opll::MELODY_CHANNELS => {
                melody += 1;
                melody - 1
            }
            Voice::Rhythm(_) => 0,
            _ => continue,
        };
        // 前の音の終わり [ms]
        let mut quiet = f64::NEG_INFINITY;
        for n in notes {
            let Some((on, off)) = actions(&n, ch, p) else { continue };
            let start = delay_ms + n.start_ms as f64 * p.tempo;
            let end = start + n.duration_ms as f64 * p.tempo;
            let mut attack = start;
            if matches!(on, Action::KeyOn { .. }) {
                if p.mute {
                    attack = start.max(quiet + DAMP_MS);
                } else if start < quiet + RELEASE_MS {
                    out.push((sample(start - DAMP_MARGIN_MS).max(sample(quiet)), Action::Damp(ch)));
                    attack = start + DAMP_MS;
                }
                quiet = end;
            }
            let attack = sample(attack);
            if matches!(on, Action::KeyOn { .. }) {
                out.push((attack.saturating_sub(KEY_OFF_SAMPLES), Action::KeyOff(ch)));
            }
            out.push((attack, on));
            // 短い音も 1 サンプルは鳴らす。打音は、続く打音の前にキーを離す
            let release = sample(end) - u64::from(matches!(on, Action::DrumOn(..)));
            out.push((release.max(attack + 1), off));
        }
    }
    out.sort_by_key(|(at, a)| (*at, matches!(a, Action::KeyOn { .. } | Action::DrumOn(..))));
    out
}

fn actions(n: &Note, ch: usize, p: &Profile) -> Option<(Action, Action)> {
    let volume = opll::volume(n.level_db);
    match (n.voice, n.pitch) {
        (Voice::Melody(v), Pitch::Key(_)) => {
            let pitch = opll::pitch(n.pitch.frequency()?, p.fnum_rate);
            let off = if p.mute { Action::Damp(ch) } else { Action::KeyOff(ch) };
            Some((Action::KeyOn { ch, patch: opll::patch(v)?, volume, pitch }, off))
        }
        // リズム部の音は高さを持たない。音高符号が来ても打音として扱う
        (Voice::Rhythm(v), Pitch::Key(_) | Pitch::Hit) => {
            let d = opll::drum(v)?;
            Some((Action::DrumOn(d, volume), Action::DrumOff(d)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_jtes::sound::parse_with;

    /// Tu 100 ms、オルガンの A4 を 4 Tu
    const A4: &[u8] = b"\x800;100;\x8130;\x51\x44\x85\x84";

    fn sound(data: &[u8], p: &Profile) -> Sound {
        parse_with(data, p.features).remove(0)
    }

    fn render(data: &[u8], p: Profile, ms: usize) -> Vec<f32> {
        let mut s = Synth::new(p, 48_000);
        s.play(&sound(data, &p), 0.0);
        let mut out = vec![0.0; 48 * ms];
        s.render(&mut out);
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// `hz` の成分の大きさ
    fn tone(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / x.len() as f64).cos();
            let a = 2.0 * PI * hz * i as f64 / 48_000.0;
            re += f64::from(v) * w * a.cos();
            im += f64::from(v) * w * a.sin();
        }
        re.hypot(im) / x.len() as f64
    }

    #[test]
    fn plays_the_pitch_for_its_length() {
        let x = render(A4, Profile::STANDARD, 600);
        let on = &x[48 * 50..48 * 350];
        assert!(rms(on) > 0.01, "{}", rms(on));
        assert!(tone(on, 440.0) > 20.0 * tone(on, 466.2));
        // オルガンの余韻が消えるのを待つ
        let levels: Vec<f32> = (400..600).step_by(25).map(|t| rms(&x[48 * t..48 * (t + 25)]) / rms(on)).collect();
        assert!(levels[7] < 0.01, "{levels:?}");
    }

    /// 50 kHz とみなした F-number で、実機と同じだけ低くなる
    #[test]
    fn tuner_profile_is_flat() {
        let x = render(A4, Profile::TU_TX100, 400);
        let on = &x[48 * 50..48 * 380];
        let best = (4300..4500).map(|f| f64::from(f) / 10.0).max_by(|a, b| tone(on, *a).total_cmp(&tone(on, *b)));
        let cents = 1200.0 * (best.unwrap() / 440.0).log2();
        assert!((-14.0..-9.0).contains(&cents), "{cents}");
    }

    /// 7 つ目のメロディ部は鳴らさず、リズム部は後ろにあっても鳴らす
    #[test]
    fn low_priority_parts_are_dropped() {
        let part = b"\x8130;\x51\x44\x85".repeat(7);
        let data = [b"\x800;100;".as_slice(), &part, b"\x8211;\x7F\x44\x85\x84"].concat();
        let e = schedule(&sound(&data, &Profile::STANDARD), &Profile::STANDARD, 0.0);
        assert_eq!(e.iter().filter(|(_, a)| matches!(a, Action::KeyOn { .. })).count(), 6);
        assert_eq!(e.iter().filter(|(_, a)| matches!(a, Action::DrumOn(Drum::Bass, _))).count(), 1);
    }

    /// タイ: 告示では 1 音、TU-TX100 では 2 音。リズム部の CTM は TU-TX100 では鳴らない
    #[test]
    fn features_change_the_score() {
        let tie = b"\x800;100;\x8130;\x9A2\x9F\x51\x44\x51\x44\x85\x84";
        let retimbre = b"\x800;100;\x8210;\x7F\x44\x8C11;\x7F\x44\x85\x84";
        for (p, notes, hits) in [(Profile::STANDARD, 1, 2), (Profile::TU_TX100, 2, 0)] {
            let on = |e: &&(u64, Action)| matches!(e.1, Action::KeyOn { .. } | Action::DrumOn(..));
            let count = |d: &[u8]| schedule(&sound(d, &p), &p, 0.0).iter().filter(on).count();
            assert_eq!((count(tie), count(retimbre)), (notes, hits));
        }
    }

    /// 続けて鳴らしても、1 音目と同じ音色になる (実機の録音と同じ)
    #[test]
    fn repeated_notes_keep_their_timbre() {
        // クラリネットの A4 を 4 Tu ずつ 3 音
        let data = [b"\x800;100;\x8121;".as_slice(), &b"\x51\x44".repeat(3), b"\x85\x84"].concat();
        for p in [Profile::STANDARD, Profile::TU_TX100] {
            let x = render(&data, p, 1300);
            let hz = 440.0 * opll::RATE / p.fnum_rate;
            let ratio = |k: usize| {
                let s = &x[48 * (400 * k + 120)..48 * (400 * k + 380)];
                20.0 * (tone(s, 3.0 * hz) / tone(s, hz)).log10()
            };
            let r = [0, 1, 2].map(ratio);
            assert!(r.iter().all(|v| (v - r[0]).abs() < 1.0), "{r:?}");
        }
    }
}
