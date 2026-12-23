//! デッキの動作音の設定と、スピーカーへの出力。
//!
//! 音は動画の音声と別の出力ストリームで鳴らす。録画・書き出し・NDI には入らない。
//! 状態は固定長のキューでコールバックに渡し、コールバックではロックもメモリの確保もしない。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use rarvs_decksound::SAMPLE_RATE;
use rarvs_decksound::assets::Assets;
use rarvs_decksound::deck::{DeckSound, DeckState};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// 出力が使えなくなってから開き直すまで
const RETRY: Duration = Duration::from_secs(3);
/// 閉じる前に音を消す時間
const FADE_OUT: Duration = Duration::from_millis(150);

/// アプリの設定 (`Params` には入れない)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeckSoundSettings {
    pub enabled: bool,
    pub volume: f32,
    /// 挿入音・装填音が終わるまで再生を待たせる
    pub wait: bool,
}

/// 画面から設定が届くまでの値。アプリの既定 (オン) は画面の側が持つ
impl Default for DeckSoundSettings {
    fn default() -> Self {
        Self { enabled: false, volume: 0.5, wait: true }
    }
}

/// 開いている出力。捨てると音を消してから閉じる
struct Link {
    tx: Producer<DeckState>,
    failed: Arc<AtomicBool>,
    /// 音が流れ始めた
    live: Arc<AtomicBool>,
    /// 一度失敗した後の開き直しか
    again: bool,
    sent: Option<DeckState>,
}

/// 処理スレッドが持つ出力の口
#[derive(Default)]
pub struct DeckSoundOutput {
    link: Option<Link>,
    retry_at: Option<Instant>,
}

impl DeckSoundOutput {
    /// 音が出る見込みか。初めて開いているあいだは出るものとみなし、一度失敗したら実際に流れるまで偽
    pub fn usable(&self) -> bool {
        self.link.as_ref().is_some_and(|l| {
            !l.failed.load(Ordering::Acquire) && (!l.again || l.live.load(Ordering::Acquire))
        })
    }

    /// 処理ループの 1 周ごとに呼ぶ。`state` が None なら閉じる。`report` は開けなかったときに理由を受け取る
    pub fn update(&mut self, state: Option<DeckState>, report: impl FnOnce(String) + Send + 'static) {
        let Some(state) = state else {
            *self = Self::default();
            return;
        };
        if self.link.as_ref().is_some_and(|l| l.failed.load(Ordering::Acquire)) {
            self.link = None;
            self.retry_at = Some(Instant::now() + RETRY);
        }
        if self.link.is_none() && self.retry_at.is_none_or(|t| Instant::now() >= t) {
            // 開き直しのたびに同じエラーを出さない
            let first = self.retry_at.is_none();
            self.link = Some(open(!first, move |e| {
                if first {
                    report(e);
                }
            }));
        }
        if let Some(l) = &mut self.link
            && l.sent != Some(state)
            && l.tx.push(state).is_ok()
        {
            l.sent = Some(state);
        }
    }
}

fn open(again: bool, report: impl FnOnce(String) + Send + 'static) -> Link {
    let (tx, rx) = RingBuffer::new(256);
    let failed = Arc::new(AtomicBool::new(false));
    let live = Arc::new(AtomicBool::new(false));
    let (flag, started) = (failed.clone(), live.clone());
    // 素材の準備とデバイスを開くのに時間がかかるので、処理スレッドでは待たない
    let spawned = std::thread::Builder::new().name("deck-sound".into()).spawn(move || {
        if let Err(e) = run(rx, &flag, &started) {
            report(format!("デッキの動作音を出力できません: {e}"));
            flag.store(true, Ordering::Release);
        }
    });
    if spawned.is_err() {
        failed.store(true, Ordering::Release);
    }
    Link { tx, failed, live, again, sent: None }
}

fn run(rx: Consumer<DeckState>, failed: &Arc<AtomicBool>, live: &AtomicBool) -> Result<(), String> {
    let closed = Arc::new(AtomicBool::new(false));
    let device = cpal::default_host().default_output_device().ok_or("出力デバイスがありません")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let voice = Voice::new(rx, config.sample_rate(), closed.clone());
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
    live.store(true, Ordering::Release);
    while !closed.load(Ordering::Acquire) && !failed.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(FADE_OUT);
    Ok(())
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
            voice.receive();
            for frame in data.chunks_mut(channels) {
                let v = voice.next();
                // 3 ch 目からは鳴らさない (サラウンドの後ろやサブウーファー)
                for (i, s) in frame.iter_mut().enumerate() {
                    *s = T::from_sample(if i < 2 { v } else { 0.0 });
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

/// コールバックの中身: 状態を受け取り、48 kHz で作った音をデバイスのレートに直す
struct Voice {
    rx: Consumer<DeckState>,
    sound: DeckSound,
    state: DeckState,
    closed: Arc<AtomicBool>,
    block: [f32; 64],
    at: usize,
    /// 補間に使う直前の 4 サンプルと、その中の位置
    recent: [f32; 4],
    phase: f64,
    step: f64,
}

impl Voice {
    fn new(rx: Consumer<DeckState>, rate: u32, closed: Arc<AtomicBool>) -> Self {
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as u64);
        Self {
            rx,
            sound: DeckSound::new(Assets::get(), seed),
            state: DeckState::EMPTY,
            closed,
            block: [0.0; 64],
            at: 64,
            recent: [0.0; 4],
            phase: 0.0,
            step: SAMPLE_RATE as f64 / rate.max(1) as f64,
        }
    }

    fn receive(&mut self) {
        while let Ok(s) = self.rx.pop() {
            self.state = s;
            self.sound.set_state(s);
        }
        if self.rx.is_abandoned() {
            self.state.gain = 0.0;
            self.sound.set_state(self.state);
            self.closed.store(true, Ordering::Release);
        }
    }

    fn next(&mut self) -> f32 {
        self.phase += self.step;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            if self.at == self.block.len() {
                self.sound.render(&mut self.block);
                self.at = 0;
            }
            self.recent.rotate_left(1);
            self.recent[3] = self.block[self.at];
            self.at += 1;
        }
        let ([a, b, c, d], t) = (self.recent, self.phase as f32);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_decksound::deck::Mechanism;
    use rarvs_decksound::layers::Motion;

    const PLAY: DeckState = DeckState {
        mechanism: Mechanism::Play,
        tape: 1,
        motion: Motion { drum: true, velocity: 1.0, ..Motion::STOPPED },
        gain: 1.0,
    };

    #[test]
    fn voice_fades_out_when_the_engine_lets_go() {
        for rate in [44_100, 48_000, 96_000] {
            let (mut tx, rx) = RingBuffer::new(8);
            let closed = Arc::new(AtomicBool::new(false));
            let mut v = Voice::new(rx, rate, closed.clone());
            tx.push(PLAY).unwrap();
            let mut run = |seconds: f32| -> f32 {
                v.receive();
                (0..(seconds * rate as f32) as usize).map(|_| v.next().abs()).fold(0.0, f32::max)
            };
            assert!(run(1.0) > 0.01);
            assert!(!closed.load(Ordering::Acquire));
            drop(tx);
            run(0.3);
            assert!(run(0.1) < 1e-3);
            assert!(closed.load(Ordering::Acquire));
        }
    }

    /// 実際のデバイスで鳴らす: `cargo test -p rarvs-gui plays_on_the_default_device -- --ignored`
    #[test]
    #[ignore = "スピーカーから音が出る"]
    fn plays_on_the_default_device() {
        let mut out = DeckSoundOutput::default();
        let (tx, errors) = std::sync::mpsc::channel();
        let states = [PLAY, DeckState { mechanism: Mechanism::Cue, motion: Motion { velocity: 9.0, ..PLAY.motion }, ..PLAY }, PLAY];
        for s in states {
            for _ in 0..100 {
                let tx = tx.clone();
                out.update(Some(DeckState { gain: 0.3, ..s }), move |e| tx.send(e).unwrap());
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        let link = out.link.as_ref().unwrap();
        assert_eq!(link.tx.slots(), 256, "コールバックが状態を読んでいない");
        assert!(link.live.load(Ordering::Acquire) && out.usable());
        out.update(None, |_| {});
        std::thread::sleep(Duration::from_millis(400));
        assert!(errors.try_recv().is_err());
    }
}
