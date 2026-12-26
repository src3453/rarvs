//! ドロップアウト補償 (DOC) の動き: どこを欠落とみなし、何で埋めるか。
//!
//! - 検出: RF エンベロープがしきい値を下回ったところ。短いドロップアウトのほかに、トラッキングずれや特殊再生の
//!   ノイズバーでも同じように働く ([`envelope_drops`])
//! - 補償: 1H 前のラインで埋める。遅延線には補償した後の信号が戻るので、欠落が続く間は最後に読めたラインが
//!   繰り返され、縦に伸びて見える
//! - 続けて `limit` を超えたところと、フィールドの頭で前のラインがないところは、灰色で埋めるか、そのまま出す
//!
//! 出典と、資料にない仮定は docs/vcr-dropout-compensation.md にまとめてある。

use rarvs_core::rng::Rng;
use std::ops::Range;

const STREAM_ENVELOPE: u64 = 0x444f_4345;
/// エンベロープを調べる間隔 [サンプル] (約 2 µs)
const STEP: usize = 32;
/// 検出をやめるのに要る、しきい値からの戻り [倍] (3 dB)
const RELEASE: f32 = 1.41;
/// ノイズバーの中でのエンベロープの揺れ (rms、比)。バーの縁が 1 本の水平線にならず、ラインの途中で切り替わる
const RIPPLE: f32 = 0.12;

/// 区間を何で埋めるか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// 埋めない (RF が途切れたまま出る)
    Raw,
    /// 前のライン (補償した後のもの)
    Previous,
    Gray,
}

/// 1 ラインの中の 1 区間
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub fill: Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Doc {
    pub enabled: bool,
    /// 欠落が始まってから埋め始めるまで / RF が戻ってから埋めるのをやめるまで [サンプル]
    pub delay: usize,
    pub hold: usize,
    /// 前のラインで続けて埋める長さの上限 [サンプル]
    pub limit: usize,
    /// 上限を超えたところを灰色で埋める
    pub gray: bool,
}

/// 上限のライン数をサンプル数に直す (0 = 上限なし)
pub fn limit_samples(lines: f32, line_samples: usize) -> usize {
    if lines > 0.0 { (lines * line_samples as f32) as usize } else { usize::MAX }
}

/// ラインごとの RF レベル `rf` (1 = 正常) がしきい値を下回る区間 [フィールドの頭からのサンプル]。
/// `lines` の外は調べない
pub fn envelope_drops(rf: &[f32], lines: Range<usize>, line_samples: usize, threshold_db: f32, seed: u64, index: u64) -> Vec<(usize, usize)> {
    let threshold = 10f32.powf(-threshold_db / 20.0);
    let lines = lines.start..lines.end.min(rf.len());
    let mut out = Vec::new();
    // 揺れを足してもしきい値に届かなければ何もない (通常再生)
    if lines.is_empty() || rf[lines.clone()].iter().all(|&v| v > 2.0 * threshold) {
        return out;
    }
    let mut since = None;
    for l in lines.clone() {
        let mut rng = Rng::derive(seed, index, l as u64, STREAM_ENVELOPE);
        for n in (0..line_samples).step_by(STEP) {
            // rf はラインの中央の値とみなして、ラインの間を補間する。雑音はラインごとの rf で決まるので、
            // 補間で浅く見えるぶんは使わない (崩れたラインを見逃すと、それが遅延線に残ってバーの中に続く)
            let t = (n + STEP / 2) as f32 / line_samples as f32 - 0.5;
            let other = if t < 0.0 { l.saturating_sub(1).max(lines.start) } else { (l + 1).min(lines.end - 1) };
            let level = rf[l].min(rf[l] + (rf[other] - rf[l]) * t.abs()) * (1.0 + RIPPLE * rng.normal());
            let at = l * line_samples + n;
            match since {
                None if level < threshold => since = Some(at),
                Some(a) if level > threshold * RELEASE => {
                    out.push((a, at));
                    since = None;
                }
                _ => {}
            }
        }
    }
    if let Some(a) = since {
        out.push((a, lines.end * line_samples));
    }
    out
}

/// 重なる・つながる区間をまとめる
pub fn merge(mut lost: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    lost.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in lost {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

impl Doc {
    /// 検出した区間 `lost` ([`merge`] 済み) を、ラインごとの区間に分ける。`end` はフィールドの終わり [サンプル]。
    ///
    /// - `no_source`: ここから始まる欠落には前のラインがない [サンプル]
    /// - `picture`: ラインの中で灰色にしてよい範囲。同期とブランキングは前のラインのものを使う
    pub fn plan(&self, lost: &[(usize, usize)], end: usize, line_samples: usize, no_source: Range<usize>, picture: Range<usize>) -> Vec<Span> {
        let ls = line_samples;
        let mut out = Vec::new();
        let mut put = |mut a: usize, b: usize, fill: Fill| {
            let b = b.min(end);
            while a < b {
                let (line, start) = (a / ls, a % ls);
                let stop = (start + b - a).min(ls);
                let mut add = |from: usize, to: usize, fill: Fill| {
                    let (start, end) = (from.max(start), to.min(stop));
                    if start < end {
                        out.push(Span { line, start, end, fill });
                    }
                };
                if fill == Fill::Gray {
                    add(0, picture.start, Fill::Previous);
                    add(picture.start, picture.end, Fill::Gray);
                    add(picture.end, ls, Fill::Previous);
                } else {
                    add(0, ls, fill);
                }
                a += stop - start;
            }
        };
        // 埋め始めた位置、終わった位置、前のラインがないまま始まったか
        let (mut since, mut until, mut dry) = (0, 0, false);
        for &(a, b) in lost {
            if !self.enabled {
                put(a, b, Fill::Raw);
                continue;
            }
            let from = if a < until { a } else { (a + self.delay).min(b) };
            if a >= until {
                since = from;
                dry = no_source.contains(&a);
            }
            put(a, from, Fill::Raw);
            if from == b {
                // 動き出す前に RF が戻った
                continue;
            }
            let last = b + self.hold;
            let stop = if dry { from } else { last.min(since.saturating_add(self.limit)).max(from) };
            put(from, stop, Fill::Previous);
            if self.gray {
                put(stop, last, Fill::Gray);
                until = last;
            } else {
                put(stop, b, Fill::Raw);
                until = stop;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LS: usize = 910;
    const DOC: Doc = Doc { enabled: true, delay: 0, hold: 16, limit: 3 * LS, gray: true };

    fn fill_at(spans: &[Span], line: usize, n: usize) -> Option<Fill> {
        spans.iter().rev().find(|s| s.line == line && (s.start..s.end).contains(&n)).map(|s| s.fill)
    }

    #[test]
    fn normal_level_detects_nothing() {
        assert!(envelope_drops(&[1.0; 262], 20..260, LS, 20.0, 1, 0).is_empty());
        // 補正しきれない程度のずれ (-10 dB) も、しきい値より上なら検出しない
        assert!(envelope_drops(&[0.316; 262], 20..260, LS, 20.0, 1, 0).is_empty());
    }

    #[test]
    fn a_noise_bar_is_found_where_the_envelope_falls() {
        // 100 ライン目を中心に、上下 20 ラインで谷になるエンベロープ
        let rf: Vec<f32> = (0..262).map(|l| ((l as f32 - 100.0).abs() / 20.0).clamp(0.02, 1.0)).collect();
        let lost = merge(envelope_drops(&rf, 20..260, LS, 20.0, 1, 0));
        let total: usize = lost.iter().map(|(a, b)| b - a).sum();
        // -20 dB = 0.1 は谷の中心から 2 ライン
        assert!((3 * LS..7 * LS).contains(&total), "{total}");
        assert!(lost.iter().all(|&(a, b)| a > 95 * LS && b < 106 * LS), "{lost:?}");
        // 縁はフィールドごとに違うところで切り替わる
        assert_ne!(lost, merge(envelope_drops(&rf, 20..260, LS, 20.0, 1, 1)));
    }

    #[test]
    fn long_loss_repeats_the_line_then_turns_gray() {
        let lost = [(50 * LS, 60 * LS)];
        let spans = DOC.plan(&lost, 262 * LS, LS, 20 * LS..21 * LS, 140..890);
        assert_eq!(fill_at(&spans, 50, 400), Some(Fill::Previous));
        assert_eq!(fill_at(&spans, 52, 400), Some(Fill::Previous));
        assert_eq!(fill_at(&spans, 53, 400), Some(Fill::Gray));
        assert_eq!(fill_at(&spans, 59, 400), Some(Fill::Gray));
        // 同期は灰色にしない
        assert_eq!(fill_at(&spans, 55, 30), Some(Fill::Previous));
        assert_eq!(fill_at(&spans, 60, 400), None);
        let snow = Doc { gray: false, ..DOC }.plan(&lost, 262 * LS, LS, 0..0, 140..890);
        assert_eq!(fill_at(&snow, 55, 400), Some(Fill::Raw));
        let endless = Doc { limit: usize::MAX, ..DOC }.plan(&lost, 262 * LS, LS, 0..0, 140..890);
        assert_eq!(fill_at(&endless, 59, 400), Some(Fill::Previous));
    }

    #[test]
    fn a_bar_at_the_top_has_no_line_to_repeat() {
        let spans = DOC.plan(&[(20 * LS, 24 * LS)], 262 * LS, LS, 20 * LS..21 * LS, 140..890);
        assert_eq!(fill_at(&spans, 20, 400), Some(Fill::Gray));
        assert_eq!(fill_at(&spans, 23, 400), Some(Fill::Gray));
    }
}
