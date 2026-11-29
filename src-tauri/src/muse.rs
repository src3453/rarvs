//! MUSE (アナログハイビジョン) の経路。`musers` でエンコード → 伝送路 → デコードする。
//!
//! MUSE は 1 フレーム (2 フィールド) 単位で処理する。`musers` は rayon で並列化しており、
//! 1 フレームにおよそ 60〜70 ms かかる (16 スレッド、リリースビルド)。
//! プレビューでは [`MuseWorker`] で別スレッドに回し、処理が追いつかないフレームは捨てる。
//! 書き出しでは [`MuseChain`] を同期的に呼んで全フレームを処理する。

use crate::ffmpeg::VideoFormat;
use crate::still::Raster;
use musers::decoder::{Decoder, DecoderConfig, DecoderMode};
use musers::encoder::{Encoder, EncoderConfig, VectorMode};
use musers::format::{DECODED_HEIGHT, DECODED_WIDTH};
use musers::signal::{MuseFrame, Picture};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use vhs_core::params::{MuseDecoderMode, MuseParams};
use vhs_core::{LinearFrame, RgbFrame};

/// MUSE のフレーム (処理格子 1122×1032、30 Hz、16:9)
pub const FORMAT: VideoFormat = VideoFormat {
    size: (DECODED_WIDTH, DECODED_HEIGHT),
    rate: (30, 1),
    aspect: (16, 9),
};

/// 静止画を置く画面
pub fn raster() -> Raster {
    let (w, h) = FORMAT.size;
    Raster {
        size: FORMAT.size,
        // 16:9 の画面に 1122 画素
        sample_aspect: w as f32 / (h as f32 * 16.0 / 9.0),
        active_start: 0,
    }
}

/// 8 bit の R'G'B' を MUSE の処理格子の画像にする (大きさが違えば双一次補間)
pub fn picture_from_rgb(f: &RgbFrame) -> Picture {
    let data = f
        .data
        .chunks_exact(3)
        .map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0))
        .collect();
    fit(Picture {
        width: f.width,
        height: f.height,
        data,
    })
}

/// シーンリニアの画像 (OpenEXR) を R'G'B' にする。白を超える分はクリップ
pub fn picture_from_linear(f: &LinearFrame) -> Picture {
    let data = f
        .data
        .chunks_exact(3)
        .map(|p| [p[0], p[1], p[2]].map(|v| bt709_oetf(v.clamp(0.0, 1.0))))
        .collect();
    fit(Picture {
        width: f.width,
        height: f.height,
        data,
    })
}

fn bt709_oetf(l: f32) -> f32 {
    if l < 0.018 {
        4.5 * l
    } else {
        1.099 * l.powf(0.45) - 0.099
    }
}

fn fit(p: Picture) -> Picture {
    if (p.width, p.height) == FORMAT.size {
        p
    } else {
        p.resize(FORMAT.size.0, FORMAT.size.1)
    }
}

/// 復号した画像を RGBA にする
pub fn picture_to_rgba(p: &Picture, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(p.data.len() * 4);
    for px in &p.data {
        for c in px {
            out.push((c.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out.push(255);
    }
}

/// エンコーダ・デコーダを作り直す必要がある設定
#[derive(Clone, Copy, PartialEq)]
struct Key {
    emphasis: bool,
    motion_vectors: bool,
    auto_motion_info: bool,
}

impl Key {
    fn of(p: &MuseParams) -> Self {
        Self {
            emphasis: p.emphasis,
            motion_vectors: p.motion_vectors,
            auto_motion_info: p.auto_motion_info,
        }
    }
}

fn decoder_config(p: &MuseParams) -> DecoderConfig {
    let lo = p.motion_threshold_low.max(0.0);
    DecoderConfig {
        emphasis: p.emphasis,
        mode: match p.decoder_mode {
            MuseDecoderMode::Full => DecoderMode::Full,
            MuseDecoderMode::IntraField => DecoderMode::IntraField,
            MuseDecoderMode::InterFrame => DecoderMode::InterFrame,
        },
        motion_threshold: (lo, p.motion_threshold_high.max(lo + 0.01)),
        ..Default::default()
    }
}

/// 1 フレームの処理時間 [ms]
#[derive(Clone, Copy, Debug, Default)]
pub struct MuseTimings {
    pub encode_ms: f32,
    pub decode_ms: f32,
}

/// エンコーダ → 伝送路 → デコーダ
pub struct MuseChain {
    key: Key,
    enc: Encoder,
    dec: Decoder,
    rng: u64,
    /// 最後に送った信号 (`.u16` 書き出し用)
    pub last_signal: Option<MuseFrame>,
    pub timings: MuseTimings,
}

impl MuseChain {
    pub fn new(p: &MuseParams, seed: u64) -> Self {
        let key = Key::of(p);
        let control = musers::control::ControlWord {
            // 自動で決めないときは「完全静止」
            motion_info: if p.auto_motion_info { 0 } else { 1 },
            ..Default::default()
        };
        Self {
            key,
            enc: Encoder::new(EncoderConfig {
                emphasis: p.emphasis,
                control,
                vectors: if p.motion_vectors {
                    VectorMode::Estimate
                } else {
                    VectorMode::Off
                },
                auto_motion_info: p.auto_motion_info,
                ..Default::default()
            }),
            dec: Decoder::new(decoder_config(p)),
            rng: seed | 1,
            last_signal: None,
            timings: MuseTimings::default(),
        }
    }

    /// 1 フレームを通す。エンコーダは 1 フレーム先読みするので、出力は 1 フレーム遅れる (最初は None)
    pub fn process(&mut self, pic: &Picture, p: &MuseParams) -> Option<Picture> {
        if Key::of(p) != self.key {
            *self = Self::new(p, self.rng);
        }
        let t = Instant::now();
        let frame = self.enc.push(pic);
        self.timings.encode_ms = t.elapsed().as_secs_f32() * 1e3;
        let mut frame = frame?;
        self.transmit(&mut frame, p);
        // デコーダの動き検出の設定は作り直さずに変えられる (前フレームを保つ)
        self.dec.set_config(decoder_config(p));
        let t = Instant::now();
        let out = self.dec.decode(&frame);
        self.timings.decode_ms = t.elapsed().as_secs_f32() * 1e3;
        self.last_signal = Some(frame);
        out
    }

    /// 伝送路: 利得の誤差と白色雑音
    fn transmit(&mut self, frame: &mut MuseFrame, p: &MuseParams) {
        let gain = 1.0 + p.gain_error_pct / 100.0;
        let noise = p.noise.max(0.0);
        if gain == 1.0 && noise == 0.0 {
            return;
        }
        let gray = musers::format::level::GRAY;
        for v in frame.data.iter_mut() {
            *v = gray + (*v - gray) * gain;
            if noise > 0.0 {
                *v += noise * self.gaussian();
            }
        }
    }

    fn next_u32(&mut self) -> u32 {
        // xorshift64*
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    fn gaussian(&mut self) -> f32 {
        let u1 = (self.next_u32() as f32 + 1.0) / 4_294_967_296.0;
        let u2 = self.next_u32() as f32 / 4_294_967_296.0;
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
    }
}

/// 復号した 1 フレーム
pub struct MuseOutput {
    pub rgba: Vec<u8>,
    pub timings: MuseTimings,
}

/// プレビュー用: MUSE の処理を別スレッドで回す。処理中に来たフレームは捨てる
pub struct MuseWorker {
    tx: Option<SyncSender<(Picture, MuseParams, u64)>>,
    pub latest: Arc<Mutex<Option<MuseOutput>>>,
    busy: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MuseWorker {
    pub fn start() -> Self {
        let (tx, rx) = sync_channel(1);
        let latest = Arc::new(Mutex::new(None));
        let busy = Arc::new(AtomicBool::new(false));
        let (out, b) = (latest.clone(), busy.clone());
        let thread = std::thread::Builder::new()
            .name("vhs-muse".into())
            .spawn(move || worker(rx, out, b))
            .unwrap();
        Self {
            tx: Some(tx),
            latest,
            busy,
            thread: Some(thread),
        }
    }

    /// 処理スレッドが空いている (次のフレームを受け取れる)
    pub fn idle(&self) -> bool {
        !self.busy.load(Ordering::Acquire)
    }

    /// 処理を頼む。前のフレームを処理中なら捨てて false
    pub fn submit(&self, pic: Picture, p: &MuseParams, seed: u64) -> bool {
        self.busy.store(true, Ordering::Release);
        match self.tx.as_ref().map(|tx| tx.try_send((pic, p.clone(), seed))) {
            Some(Ok(())) => true,
            Some(Err(TrySendError::Full(_))) => true,
            Some(Err(TrySendError::Disconnected(_))) | None => false,
        }
    }
}

impl Drop for MuseWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn worker(
    rx: Receiver<(Picture, MuseParams, u64)>,
    out: Arc<Mutex<Option<MuseOutput>>>,
    busy: Arc<AtomicBool>,
) {
    let mut chain: Option<MuseChain> = None;
    while let Ok((pic, p, seed)) = rx.recv() {
        let c = chain.get_or_insert_with(|| MuseChain::new(&p, seed));
        if let Some(dec) = c.process(&pic, &p) {
            let mut rgba = Vec::new();
            picture_to_rgba(&dec, &mut rgba);
            *out.lock().unwrap() = Some(MuseOutput {
                rgba,
                timings: c.timings,
            });
        }
        busy.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 色の付いた画像が MUSE を通ってもおおむね同じ色で戻る (雑音・利得誤差あり)
    #[test]
    fn chain_roundtrip_keeps_colors() {
        let p = MuseParams {
            enabled: true,
            noise: 0.5,
            gain_error_pct: 5.0,
            ..Default::default()
        };
        let mut f = RgbFrame::new(754, 480);
        for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
            let x = i % 754;
            px.copy_from_slice(if x < 377 { &[200, 60, 40] } else { &[40, 90, 200] });
        }
        let pic = picture_from_rgb(&f);
        assert_eq!((pic.width, pic.height), FORMAT.size);
        let mut chain = MuseChain::new(&p, 1);
        assert!(chain.process(&pic, &p).is_none());
        let out = chain.process(&pic, &p).expect("2 フレーム目から出る");
        let at = |x: usize| out.at(x, DECODED_HEIGHT / 2).map(|v| (v * 255.0) as i32);
        let (l, r) = (at(200), at(900));
        for (got, want) in [(l, [200, 60, 40]), (r, [40, 90, 200])] {
            for c in 0..3 {
                assert!((got[c] - want[c]).abs() < 25, "{got:?} vs {want:?}");
            }
        }
        let mut rgba = Vec::new();
        picture_to_rgba(&out, &mut rgba);
        assert_eq!(rgba.len(), FORMAT.size.0 * FORMAT.size.1 * 4);
    }
}
