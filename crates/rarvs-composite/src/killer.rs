//! 位相のそろい方で色の有無を決めるカラーキラー ([`ColorKillerMode::Phase`](crate::params::ColorKillerMode))。
//!
//! 雑音だけのラインにも振幅のピークはあるが、位相はラインごとにばらばらになる。そこで、
//! バーストを振幅で正規化してから [`LAG`] ライン前のものとの位相差を平均し、平均がどれだけ打ち消されずに
//! 残るか (そろい方、0〜1) で判定する。閾値は雑音に比例した振幅になり、実機のキャプチャカードの測定と合う
//! (docs/color-killer-threshold.md)。
//!
//! 固定の基準位相とではなく前のラインと比べるので、テープのゆっくりした位相の動きや発振器の周波数ずれは影響しない。
//! 判定はフィールドごとに 1 回で、画面全体の色が一度に切り替わる。

/// 比べる相手のライン。くし形フィルタ (デッキと受像機、NTSC は 1H・PAL は 2H) は近くのラインの雑音を混ぜるので、
/// それより離す。偶数なので PAL のスウィンギングバーストでも同じ向きどうしになる
pub(crate) const LAG: usize = 8;
/// 平均の時定数 [ライン]
const AVERAGE_LINES: f32 = 256.0;
/// 正規化で振幅に足す値 [IRE]。無信号で 0 / 0 にならず、ごく弱いバーストはそろっていても色が消える。
/// これより小さいラインは、画面全体で色が出ていても (帰線区間など) 色を出さない
pub(crate) const FLOOR_IRE: f32 = 0.5;
/// 色を出す・消すそろい方。間はそれまでの状態を保つ
const COHERENCE_ON: f32 = 0.53;
const COHERENCE_OFF: f32 = 0.47;

#[derive(Clone, Debug)]
pub(crate) struct PhaseKiller {
    /// 直前の LAG ラインの (位相, 重み)。`lines % LAG` が最も古い
    history: [(f32, f32); LAG],
    /// 位相差の平均 (複素数)
    avg: (f32, f32),
    /// バースト振幅の平均 [IRE]
    level: f32,
    /// リセットしてからのライン数
    lines: u64,
    killed: bool,
}

impl PhaseKiller {
    pub fn new() -> Self {
        Self { history: [(0.0, 0.0); LAG], avg: (0.0, 0.0), level: 0.0, lines: 0, killed: true }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// 1 ラインのバーストの位相 [rad] と、ゲート全体で測った振幅 [IRE] を平均に加える
    pub fn feed(&mut self, phase: f32, amp: f32) {
        let w = amp / (amp + FLOOR_IRE);
        let slot = (self.lines % LAG as u64) as usize;
        let (prev_phase, prev_w) = std::mem::replace(&mut self.history[slot], (phase, w));
        self.lines += 1;
        if self.lines <= LAG as u64 {
            return;
        }
        // 始めのうちは単純平均にして、最初のフィールドから判定できるようにする
        let k = (1.0 / (self.lines - LAG as u64) as f32).max(1.0 / AVERAGE_LINES);
        let (d, m) = (phase - prev_phase, w * prev_w);
        self.avg.0 += k * (m * d.cos() - self.avg.0);
        self.avg.1 += k * (m * d.sin() - self.avg.1);
        self.level += k * (amp - self.level);
    }

    /// そろい方 (0〜1)。位相差には 2 ラインぶんのばらつきが入るので、平方根で 1 ラインぶんに戻す
    pub fn coherence(&self) -> f32 {
        self.avg.0.hypot(self.avg.1).sqrt()
    }

    /// 多くのラインで平均したバースト振幅 [IRE]。ノイズバーなどでバーストが途切れたラインの ACC に使う
    /// (そのラインの振幅で割ると、色ノイズが最大のゲインで増幅される)
    pub fn level(&self) -> f32 {
        self.level
    }

    /// ここまでの平均で判定し直し、色を消すかどうかを返す
    pub fn decide(&mut self) -> bool {
        self.killed = self.coherence() < if self.killed { COHERENCE_ON } else { COHERENCE_OFF };
        self.killed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 振幅をゆっくり下げてから上げ、消える振幅と戻る振幅を返す
    fn edges() -> (f32, f32) {
        let mut k = PhaseKiller::new();
        let mut step = |amp: f32| {
            for i in 0..2000 {
                k.feed(i as f32 * std::f32::consts::PI, amp);
            }
            k.decide()
        };
        let level = |i: usize| i as f32 * 0.01;
        let off = (0..200).rev().map(level).find(|a| step(*a)).unwrap();
        let on = (0..200).map(level).find(|a| !step(*a)).unwrap();
        (off, on)
    }

    #[test]
    fn hysteresis_separates_the_two_edges() {
        let (off, on) = edges();
        assert!((0.4..0.5).contains(&off), "{off}");
        assert!((0.5..0.7).contains(&on), "{on}");
    }

    #[test]
    fn scrambled_phase_is_killed_at_full_amplitude() {
        let mut k = PhaseKiller::new();
        let mut x = 1u32;
        for _ in 0..2000 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            k.feed(x as f32 / u32::MAX as f32 * std::f32::consts::TAU, 20.0);
        }
        assert!(k.decide());
    }
}
