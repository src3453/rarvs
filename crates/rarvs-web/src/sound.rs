//! 書き出す動画の音声。デスクトップ版の書き出し (`export_sound`) と同じく、テープの音声トラックを通す。

use crate::command::parse_params;
use crate::format::VideoFormat;
use crate::levels::Envelope;
use crate::muse;
use rarvs_fx::audio::AudioProcessor;

pub struct Sound {
    /// 音声の処理を切っているときは None (元の音声をそのまま使う)
    processor: Option<AudioProcessor>,
    /// まだ捨てていない、頭の遅れ [フレーム]
    late: usize,
    latency: usize,
    envelope: Envelope,
}

impl Sound {
    pub fn new(args: &str, sample_rate: u32) -> Result<Self, String> {
        let p = parse_params(args)?;
        let processor = p.audio.enabled.then(|| AudioProcessor::new(&p.audio, &p.audio_env(), sample_rate));
        let latency = processor.as_ref().map_or(0, AudioProcessor::latency);
        let (n, d) = if p.hd() { muse::FORMAT } else { VideoFormat::of(p.tv()) }.rate;
        Ok(Self { processor, late: latency, latency, envelope: Envelope::new(sample_rate, n as f64 / d as f64, latency) })
    }

    pub fn process(&mut self, mut buf: Vec<f32>) -> Vec<f32> {
        if let Some(p) = &mut self.processor {
            p.process(&mut buf);
        }
        self.envelope.push(&buf);
        let cut = self.late.min(buf.len() / 2);
        self.late -= cut;
        buf.drain(..cut * 2);
        buf
    }

    pub fn finish(&mut self) -> Vec<f32> {
        self.process(vec![0.0; self.latency * 2])
    }

    pub fn levels(&self, field: u64) -> [f32; 2] {
        self.envelope.get(field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_ntsc::Params;

    fn sound(enabled: bool) -> Sound {
        let mut p = Params::default();
        p.audio.enabled = enabled;
        Sound::new(&serde_json::json!({ "params": p }).to_string(), 44_100).unwrap()
    }

    /// 処理の遅れを詰めて、長さも時刻も元の音声に揃える
    #[test]
    fn output_lines_up_with_the_input() {
        let n = 44_100;
        // 0.5 秒から鳴り始める 440 Hz
        let input: Vec<f32> = (0..n)
            .flat_map(|i| [if i < n / 2 { 0.0 } else { (i as f32 * 440.0 * std::f32::consts::TAU / n as f32).sin() * 0.5 }; 2])
            .collect();
        for enabled in [false, true] {
            let mut s = sound(enabled);
            let mut out: Vec<f32> = input.chunks(2 * 1000).flat_map(|c| s.process(c.to_vec())).collect();
            out.extend(s.finish());
            assert_eq!(out.len(), input.len());
            let start = out.chunks_exact(2).position(|f| f[0].abs() > 0.2).unwrap();
            assert!(start.abs_diff(n / 2) < 200, "{enabled}: {start}");
            assert!(s.levels(10)[0] < 0.1 && s.levels(50)[0] > 0.2);
        }
    }
}
