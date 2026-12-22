//! OSD のレベルメーターに渡す音声のピーク。

use std::sync::Mutex;

/// 鳴らしている音声のピーク。音声スレッドが書き、エンジンがフィールドごとに読む
#[derive(Default)]
pub struct AudioLevels(Mutex<State>);

#[derive(Default)]
struct State {
    sources: u32,
    peak: [f32; 2],
}

/// 音声スレッドが動いている間持っておく
pub struct Feeding<'a>(&'a AudioLevels);

impl AudioLevels {
    pub fn feed(&self) -> Feeding<'_> {
        self.0.lock().unwrap().sources += 1;
        Feeding(self)
    }

    /// 前に読んでからのピーク。音声がなければ None
    pub fn take(&self) -> Option<[f32; 2]> {
        let mut s = self.0.lock().unwrap();
        let peak = std::mem::take(&mut s.peak);
        (s.sources > 0).then_some(peak)
    }
}

impl Feeding<'_> {
    /// `buf` は左右交互
    pub fn push(&self, buf: &[f32]) {
        let mut s = self.0.0.lock().unwrap();
        peak_into(&mut s.peak, buf);
    }
}

impl Drop for Feeding<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().sources -= 1;
    }
}

fn peak_into(peak: &mut [f32; 2], buf: &[f32]) {
    for s in buf.chunks_exact(2) {
        for c in 0..2 {
            peak[c] = peak[c].max(s[c].abs());
        }
    }
}

/// 書き出し用: 音声全体の、フィールドごとのピーク
pub struct Envelope {
    fields: Vec<[f32; 2]>,
    /// 1 フィールドのサンプル数
    period: f64,
    /// 次のサンプルの番号 (処理の遅れのぶんは負)
    at: i64,
}

impl Envelope {
    pub fn new(sample_rate: u32, field_rate: f64, latency: usize) -> Self {
        Self { fields: Vec::new(), period: sample_rate as f64 / field_rate, at: -(latency as i64) }
    }

    pub fn push(&mut self, buf: &[f32]) {
        for s in buf.chunks_exact(2) {
            if self.at >= 0 {
                let i = (self.at as f64 / self.period) as usize;
                if self.fields.len() <= i {
                    self.fields.resize(i + 1, [0.0; 2]);
                }
                peak_into(&mut self.fields[i], s);
            }
            self.at += 1;
        }
    }

    /// 音声が終わったあとは無音
    pub fn get(&self, field: u64) -> [f32; 2] {
        self.fields.get(field as usize).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_need_a_source_and_reset_after_reading() {
        let l = AudioLevels::default();
        assert_eq!(l.take(), None);
        let f = l.feed();
        f.push(&[0.1, -0.5, 0.3, 0.2]);
        assert_eq!(l.take(), Some([0.3, 0.5]));
        assert_eq!(l.take(), Some([0.0; 2]));
        drop(f);
        assert_eq!(l.take(), None);
    }

    #[test]
    fn envelope_follows_fields_and_skips_latency() {
        let mut e = Envelope::new(100, 10.0, 5);
        // 遅れの 5 サンプルは捨て、続く 10 サンプルが最初のフィールド
        let mut s = vec![0.0f32; 2 * 25];
        s[2 * 2] = 1.0;
        s[2 * 14 + 1] = -0.5;
        s[2 * 15] = 0.25;
        e.push(&s);
        assert_eq!((e.get(0), e.get(1), e.get(9)), ([0.0, 0.5], [0.25, 0.0], [0.0, 0.0]));
    }
}
