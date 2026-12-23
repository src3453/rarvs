//! 通常再生のトラッキング (キャプスタンの位相) のずれと、自動補正。
//!
//! テープを入れた直後やサーチから戻った直後は、CTL パルスに対するヘッドの位相が合っていないことがある。
//! ずれはトラックピッチを単位とする符号付きの量で、CTL パルスが 2 トラックに 1 つなので 2 で一周する。
//!
//! 自動補正はずれの量を直接は知らない。少し動かしては RF エンベロープを測り、大きくなる向きへ進み、
//! 行き過ぎたら刻みを半分にして戻る (山登り)。最初の向きが外れると、いったん画が悪くなってから直る。

use crate::deck::{DeckParams, Head, limiter};
use rarvs_core::rng::Rng;

const STREAM_TRACKING: u64 = 0x5452_4b47;
/// 画面の上下でのずれの差 (ずれに対する割合)。ノイズはずれの大きい側の端から広がる
const TILT: f32 = 0.5;
/// 最初の刻みと、探すのをやめる刻み [トラック]
const FIRST_STEP: f32 = 0.25;
const LAST_STEP: f32 = 0.03;
/// 端から探して終わるまでのおよその測定回数と、打ち切る回数
const TYPICAL_WINDOWS: f32 = 12.0;
const MAX_WINDOWS: u32 = 24;
/// エンベロープ検波の雑音 (正常な RF = 1)
const DETECTOR_NOISE: f32 = 0.004;

/// 2 トラックで一周する位相を -1..1 に直す
fn wrap(x: f32) -> f32 {
    x - 2.0 * (x / 2.0).round()
}

/// 1 走査の位置 `pos` (0 = 上端、1 = 下端) でヘッドがトラックを踏む割合
fn overlap(offset: f32, width: f32, pos: f32) -> f32 {
    let u = offset.abs() * (1.0 + TILT * (2.0 * pos - 1.0) * offset.signum());
    Head::centered(width, 0).overlap(u as f64, 0)
}

/// ずれ `offset` [トラック] のときのラインごとの RF レベル (1 = 正常)。ずれがなければ空
pub fn rf_profile(p: &DeckParams, offset: f32, lines: usize) -> Vec<f32> {
    if offset == 0.0 {
        return Vec::new();
    }
    let (width, last) = (p.tape_speed.head_width(), lines.saturating_sub(1).max(1) as f32);
    (0..lines).map(|l| limiter(overlap(offset, width, l as f32 / last))).collect()
}

#[derive(Clone, Debug)]
struct Search {
    /// 今の測定で経ったフィールド数と、終えた測定の数
    fields: u32,
    windows: u32,
    /// 動かし始めた位置と、今までで最も RF が大きかった位置・そのレベル
    from: f32,
    best: f32,
    level: Option<f32>,
    step: f32,
    /// 一度でも RF が大きくなった (向きが分かった)
    climbed: bool,
}

/// トラッキングの状態
#[derive(Clone, Debug, Default)]
pub struct Tracking {
    /// 位相のずれ [トラック]。手動の調整 (`DeckParams::tracking`) は含まない
    offset: f32,
    manual: f32,
    events: u64,
    search: Option<Search>,
}

impl Tracking {
    /// テープの読み込み・サーチからの復帰などで位相がずれる
    pub fn disturb(&mut self, p: &DeckParams, seed: u64) {
        self.events += 1;
        self.manual = p.tracking;
        let mut rng = Rng::derive(seed, self.events, 0, STREAM_TRACKING);
        let size = p.tracking_shift.clamp(0.0, 1.0) * (0.6 + 0.4 * rng.uniform());
        let sign = if rng.uniform() < 0.5 { -1.0 } else { 1.0 };
        self.offset = sign * size;
        let step = if rng.uniform() < 0.5 { -FIRST_STEP } else { FIRST_STEP };
        self.search = (p.auto_tracking && size > 0.0).then_some(Search {
            fields: 0,
            windows: 0,
            from: self.offset,
            best: self.offset,
            level: None,
            step,
            climbed: false,
        });
    }

    /// 手動の調整を含めた今のずれ [トラック] (-1..1)
    pub fn offset(&self) -> f32 {
        wrap(self.offset + self.manual)
    }

    /// 自動補正の最中
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// 1 フィールド進める。自動補正は通常再生中だけ働く
    pub fn step(&mut self, p: &DeckParams, seed: u64, field_rate: f32, playing: bool) {
        // 手で動かしたら自動補正をやめる
        if self.manual != p.tracking || !p.auto_tracking {
            self.search = None;
        }
        self.manual = p.tracking;
        if p.tracking_shift <= 0.0 {
            (self.offset, self.search) = (0.0, None);
        }
        let (Some(s), true) = (&mut self.search, playing) else { return };
        let window = ((p.auto_tracking_s.max(0.2) * field_rate / TYPICAL_WINDOWS) as u32).max(4);
        s.fields += 1;
        // 前半で動かし、後半は落ち着くのを待って測る (最初の 1 回は動かさずに測る)
        let target = if s.level.is_some() { s.best + s.step } else { s.best };
        self.offset = s.from + (target - s.from) * (s.fields as f32 / (window / 2) as f32).min(1.0);
        if s.fields < window {
            return;
        }
        let total = wrap(self.offset + self.manual);
        let width = p.tape_speed.head_width();
        let mean = (0..16).map(|i| overlap(total, width, (i as f32 + 0.5) / 16.0)).sum::<f32>() / 16.0;
        let mut rng = Rng::derive(seed, self.events, s.windows as u64 + 1, STREAM_TRACKING);
        let level = mean + DETECTOR_NOISE * rng.normal();
        (s.fields, s.windows, s.from) = (0, s.windows + 1, self.offset);
        match s.level {
            None => s.level = Some(level),
            Some(best) if level > best => {
                (s.best, s.level, s.climbed) = (target, Some(level), true);
            }
            // 最初の向きが外れただけなら、刻みはそのままで逆へ
            Some(_) if !s.climbed => (s.step, s.climbed) = (-s.step, true),
            Some(_) => s.step *= -0.5,
        }
        if s.step.abs() < LAST_STEP || s.windows >= MAX_WINDOWS {
            // 残りは刻みより小さい
            self.offset = -self.manual;
            self.search = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 60_000.0 / 1001.0;

    fn params(auto_tracking: bool) -> DeckParams {
        DeckParams { tracking_shift: 1.0, auto_tracking, ..Default::default() }
    }

    #[test]
    fn auto_tracking_converges() {
        for manual in [0.0, 0.4, -0.7] {
            for speed in [crate::deck::TapeSpeed::Sp, crate::deck::TapeSpeed::Ep] {
                let p = DeckParams { tracking: manual, tape_speed: speed, ..params(true) };
                for seed in 0..200 {
                    let mut t = Tracking::default();
                    t.disturb(&p, seed);
                    let mut n = 0;
                    let mut last = t.offset();
                    while t.searching() {
                        last = t.offset();
                        t.step(&p, seed, RATE, true);
                        n += 1;
                    }
                    let secs = n as f32 / RATE;
                    assert!(secs < 2.1 * p.auto_tracking_s, "{seed}: {secs}");
                    // 終わりに合わせ込むぶんは目に見えない大きさ
                    let limit = if speed == crate::deck::TapeSpeed::Ep { 0.25 } else { 0.1 };
                    assert!(last.abs() < limit, "{speed:?} {manual} {seed}: {last}");
                    assert!(t.offset().abs() < 1e-5);
                }
            }
        }
    }

    /// 自動補正がなければずれたままで、手動の調整で打ち消せる
    #[test]
    fn manual_tracking_cancels_the_shift() {
        let mut p = params(false);
        let mut t = Tracking::default();
        t.disturb(&p, 3);
        for _ in 0..600 {
            t.step(&p, 3, RATE, true);
        }
        let o = t.offset();
        assert!(o.abs() >= 0.59);
        p.tracking = -o;
        t.step(&p, 3, RATE, true);
        assert!(t.offset().abs() < 1e-5);
    }

    /// 手で動かすと自動補正をやめ、再生していないあいだは進まない
    #[test]
    fn search_waits_for_play_and_yields_to_manual() {
        let mut p = params(true);
        let mut t = Tracking::default();
        t.disturb(&p, 1);
        let o = t.offset();
        for _ in 0..600 {
            t.step(&p, 1, RATE, false);
        }
        assert!(t.searching() && t.offset() == o);
        p.tracking = 0.1;
        t.step(&p, 1, RATE, true);
        assert!(!t.searching());
    }

    #[test]
    fn no_shift_by_default() {
        let p = DeckParams::default();
        let mut t = Tracking::default();
        t.disturb(&p, 1);
        t.step(&p, 1, RATE, true);
        assert!(t.offset() == 0.0 && !t.searching());
        assert!(rf_profile(&p, t.offset(), 263).is_empty());
    }

    /// ノイズはずれの向きに応じて画面の上か下の端に寄る
    #[test]
    fn noise_enters_from_one_edge() {
        let p = DeckParams::default();
        let down = rf_profile(&p, 0.6, 263);
        let up = rf_profile(&p, -0.6, 263);
        assert!(down[20] > 0.5 && down[250] < 0.1, "{} {}", down[20], down[250]);
        assert!(up[20] < 0.1 && up[250] > 0.5, "{} {}", up[20], up[250]);
    }
}
