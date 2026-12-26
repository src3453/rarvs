//! 動画の音声を既定の出力デバイスで鳴らす口 (cpal)。Windows では `procaudio` の WASAPI を使う。
//!
//! 100 ms の固定長のキューに 48 kHz ステレオで書き込み、コールバックがデバイスのレートに直して鳴らす。
//! コールバックではロックもメモリの確保もしない。

use crate::ffmpeg::AUDIO_RATE;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// キューの長さ (100 ms)
const FRAMES: usize = AUDIO_RATE as usize / 10;

pub struct Render {
    tx: RefCell<Producer<f32>>,
    failed: Arc<AtomicBool>,
    /// 溜められるフレーム数
    pub frames: u32,
    /// 捨てると止まる
    _stream: cpal::Stream,
}

/// 既定の出力デバイス
pub fn open_render() -> Result<Render, String> {
    let device = cpal::default_host().default_output_device().ok_or("出力デバイスがありません")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let (tx, rx) = RingBuffer::new(FRAMES * 2);
    let voice = Voice::new(rx, config.sample_rate());
    let failed = Arc::new(AtomicBool::new(false));
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, voice, failed.clone()),
        SampleFormat::I16 => build::<i16>(&device, config, voice, failed.clone()),
        SampleFormat::U16 => build::<u16>(&device, config, voice, failed.clone()),
        SampleFormat::I32 => build::<i32>(&device, config, voice, failed.clone()),
        f => return Err(format!("未対応のサンプル形式 {f}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Render { tx: RefCell::new(tx), failed, frames: FRAMES as u32, _stream: stream })
}

impl Render {
    /// デバイスが外れるなどして、もう鳴らせない
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// あと何フレーム書き込めるか
    pub fn space(&self) -> Result<u32, String> {
        Ok((self.tx.borrow().slots() / 2) as u32)
    }

    /// `src` (インターリーブ) をそのまま書き込む。長さは [`Self::space`] まで
    pub fn write(&self, src: &[f32]) -> Result<(), String> {
        let mut tx = self.tx.borrow_mut();
        let chunk = tx.write_chunk_uninit(src.len()).map_err(|e| e.to_string())?;
        chunk.fill_from_iter(src.iter().copied());
        Ok(())
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut voice: Voice,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels.max(1) as usize;
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for frame in data.chunks_mut(channels) {
                let [l, r] = voice.next();
                if let [mono] = frame {
                    *mono = T::from_sample((l + r) * 0.5);
                    continue;
                }
                // 3 ch 目からは鳴らさない (サラウンドの後ろやサブウーファー)
                for (i, s) in frame.iter_mut().enumerate() {
                    *s = T::from_sample([l, r].get(i).copied().unwrap_or(0.0));
                }
            }
        },
        move |e| {
            // 自動で切り替わったときや一時的な途切れでは、ストリームは生きている
            if !matches!(e.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                failed.store(true, Ordering::Release);
            }
        },
        None,
    )
}

/// コールバックの中身: キューの 48 kHz の音をデバイスのレートに直す。キューが空なら無音
struct Voice {
    rx: Consumer<f32>,
    /// 補間に使う直前の 4 フレームと、その中の位置
    recent: [[f32; 2]; 4],
    phase: f64,
    step: f64,
}

impl Voice {
    fn new(rx: Consumer<f32>, rate: u32) -> Self {
        Self { rx, recent: [[0.0; 2]; 4], phase: 0.0, step: AUDIO_RATE as f64 / rate.max(1) as f64 }
    }

    fn next(&mut self) -> [f32; 2] {
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.recent.rotate_left(1);
            // 書き込みは必ず左右の組なので、左があれば右もある
            self.recent[3] = match self.rx.read_chunk(2) {
                Ok(c) => {
                    let mut lr = c.into_iter();
                    [lr.next().unwrap_or(0.0), lr.next().unwrap_or(0.0)]
                }
                Err(_) => [0.0; 2],
            };
        }
        let ([a, b, c, d], t) = (self.recent, self.phase as f32);
        std::array::from_fn(|i| {
            let (a, b, c, d) = (a[i], b[i], c[i], d[i]);
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どのデバイスのレートでも高さと左右が変わらず、キューが空になったら無音になる
    #[test]
    fn voice_converts_the_rate_and_keeps_channels() {
        for rate in [16_000u32, 44_100, 48_000, 96_000] {
            let (mut tx, rx) = RingBuffer::new(FRAMES * 2);
            for i in 0..FRAMES {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / AUDIO_RATE as f32).sin();
                tx.push(v).unwrap();
                tx.push(-0.5 * v).unwrap();
            }
            let mut voice = Voice::new(rx, rate);
            let n = rate as usize / 10;
            let out: Vec<[f32; 2]> = (0..n).map(|_| voice.next()).collect();
            let rises = out.windows(2).filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0).count();
            assert!((43..=45).contains(&rises), "{rate}: {rises}");
            assert!(out.iter().all(|[l, r]| (r + 0.5 * l).abs() < 1e-4));
            assert!(out.iter().any(|v| v[0] > 0.9));
            for _ in 0..16 {
                voice.next();
            }
            assert_eq!(voice.next(), [0.0; 2]);
        }
    }
}
