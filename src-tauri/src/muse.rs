//! MUSE (アナログハイビジョン) の経路。エンコード → 伝送路 → デコードを通す。
//!
//! MUSE は 1 フレーム (2 フィールド) 単位で処理する。既定では `rarvs-muse` crate 内の GPU 版を使い、
//! 1 フレームが数 ms (読み戻し込み) で終わる。GPU が使えないか `MuseParams::gpu` が偽なら CPU 版
//! (`rarvs-muse` の CPU 版、rayon で並列化、1 フレーム 60〜90 ms) に戻る。
//! プレビューでは [`MuseWorker`] で別スレッドに回し、処理が追いつかないフレームは捨てる。
//! 書き出しでは [`MuseChain`] を同期的に呼んで全フレームを処理する。
//!
//! Web 版 (`crates/rarvs-web`) もこのファイルを使う。wasm では GPU 版と別スレッドを省き、CPU 版だけになる。

use crate::format::VideoFormat;
use crate::still::Raster;
use crate::wvhs::{WvhsChain, picture_from_rgb8_into};
use rarvs_muse::decoder::{Decoder, DecoderConfig, DecoderMode};
use rarvs_muse::encoder::{Encoder, EncoderConfig, VectorMode};
use rarvs_muse::format::{DECODED_HEIGHT, DECODED_WIDTH};
use rarvs_muse::signal::{MuseFrame, Picture};
#[cfg(not(target_arch = "wasm32"))]
use rarvs_muse::{GpuContext, GpuMuseChain, MuseInput, Transmission};
use rarvs_ntsc::params::{MuseDecoderMode, MuseParams, WvhsParams};
use rarvs_ntsc::{LinearFrame, RgbFrame};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
pub use worker::MuseWorker;
use web_time::Instant;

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

/// 8 bit の R'G'B' を MUSE の処理格子の画像にする (大きさが違えば双一次補間)。CPU 版用
fn picture_from_rgb(f: &RgbFrame) -> Picture {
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

/// シーンリニアの画像 (OpenEXR) を R'G'B' にする。白を超える分はクリップ。CPU 版用
fn picture_from_linear(f: &LinearFrame) -> Picture {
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
fn picture_to_rgba(p: &Picture, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(p.data.len() * 4);
    for px in &p.data {
        for c in px {
            out.push((c.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        out.push(255);
    }
}

/// MUSE の経路への入力 (変換・縮小は MUSE の経路の中で行う)
#[derive(Clone, Copy)]
pub enum MuseIn<'a> {
    Rgb(&'a RgbFrame),
    Linear(&'a LinearFrame),
}

/// [`MuseWorker`] に渡す入力 (所有権つき)
pub enum MuseOwnedIn {
    Rgb(RgbFrame),
    Linear(LinearFrame),
}

impl MuseOwnedIn {
    pub(crate) fn as_in(&self) -> MuseIn<'_> {
        match self {
            Self::Rgb(f) => MuseIn::Rgb(f),
            Self::Linear(f) => MuseIn::Linear(f),
        }
    }
}

/// GPU (プロセスで 1 つ)。使えなければ None (理由は一度だけ標準エラーに出す)
#[cfg(not(target_arch = "wasm32"))]
fn gpu_context() -> Option<&'static GpuContext> {
    static GPU: OnceLock<Option<GpuContext>> = OnceLock::new();
    GPU.get_or_init(|| match GpuContext::new() {
        Ok(g) => {
            crate::debuglog::push("muse", &format!("GPU {}", g.adapter_name));
            Some(g)
        }
        Err(e) => {
            crate::debuglog::push("muse", &format!("GPU を使えないので CPU で処理する ({e})"));
            None
        }
    })
    .as_ref()
}

/// エンコーダ・デコーダを作り直す必要がある設定
#[derive(Clone, Copy, PartialEq)]
struct Key {
    gpu: bool,
    emphasis: bool,
    motion_vectors: bool,
    auto_motion_info: bool,
}

impl Key {
    fn of(p: &MuseParams) -> Self {
        Self {
            gpu: p.gpu,
            emphasis: p.emphasis,
            motion_vectors: p.motion_vectors,
            auto_motion_info: p.auto_motion_info,
        }
    }
}

fn encoder_config(p: &MuseParams) -> EncoderConfig {
    let control = rarvs_muse::control::ControlWord {
        // 自動で決めないときは「完全静止」
        motion_info: if p.auto_motion_info { 0 } else { 1 },
        ..Default::default()
    };
    EncoderConfig {
        emphasis: p.emphasis,
        control,
        vectors: if p.motion_vectors {
            VectorMode::Estimate
        } else {
            VectorMode::Off
        },
        auto_motion_info: p.auto_motion_info,
        ..Default::default()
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

/// 1 フレームの処理時間 [ms]。GPU 版ではエンコードがコマンドの記録と入力の転送、
/// デコードが GPU の処理の終わりを待って出力を読み戻すまで (GPU の処理時間はこちらに入る)
#[derive(Clone, Copy, Debug, Default)]
pub struct MuseTimings {
    pub encode_ms: f32,
    pub decode_ms: f32,
    /// W-VHS の記録・再生 (MUSE の後に通すときはその分)
    pub tape_ms: f32,
}

enum Backend {
    #[cfg(not(target_arch = "wasm32"))]
    Gpu {
        gpu: &'static GpuContext,
        chain: Box<GpuMuseChain>,
    },
    Cpu {
        enc: Box<Encoder>,
        dec: Box<Decoder>,
        /// 最後に復号した画像
        out: Option<Picture>,
        /// 最後に送った信号 (伝送路の後)
        signal: Option<MuseFrame>,
    },
}

/// エンコーダ → 伝送路 → デコーダ
pub struct MuseChain {
    key: Key,
    backend: Backend,
    rng: u64,
    seed: u64,
    pub timings: MuseTimings,
}

impl MuseChain {
    pub fn new(p: &MuseParams, seed: u64) -> Self {
        let cpu = || Backend::Cpu {
            enc: Box::new(Encoder::new(encoder_config(p))),
            dec: Box::new(Decoder::new(decoder_config(p))),
            out: None,
            signal: None,
        };
        #[cfg(target_arch = "wasm32")]
        let backend = cpu();
        #[cfg(not(target_arch = "wasm32"))]
        let backend = match gpu_context().filter(|_| p.gpu) {
            Some(gpu) => Backend::Gpu {
                gpu,
                chain: Box::new(GpuMuseChain::new(gpu, encoder_config(p), decoder_config(p))),
            },
            None => cpu(),
        };
        Self {
            key: Key::of(p),
            backend,
            rng: seed | 1,
            seed,
            timings: MuseTimings::default(),
        }
    }

    /// GPU で処理している
    pub fn on_gpu(&self) -> bool {
        !matches!(self.backend, Backend::Cpu { .. })
    }

    /// 1 フレームを通す。エンコーダは 1 フレーム先読みするので、出力は 1 フレーム遅れる
    /// (最初は false)。true なら [`Self::read_rgba`] で復号したフレームを読める
    pub fn process(&mut self, input: MuseIn<'_>, p: &MuseParams) -> bool {
        if Key::of(p) != self.key {
            *self = Self::new(p, self.seed);
        }
        let gain = 1.0 + p.gain_error_pct / 100.0;
        let noise = p.noise.max(0.0);
        let channel_mhz = if p.channel_filter {
            p.channel_mhz.clamp(0.5, 8.1)
        } else {
            0.0
        };
        match &mut self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Gpu { gpu, chain } => {
                let t = Instant::now();
                // デコーダの動き検出の設定は作り直さずに変えられる (前フレームを保つ)
                chain.dec.set_config(decoder_config(p));
                let input = match input {
                    MuseIn::Rgb(f) => MuseInput::Rgb8 {
                        data: &f.data,
                        width: f.width as u32,
                        height: f.height as u32,
                    },
                    MuseIn::Linear(f) => MuseInput::LinearRgb {
                        data: &f.data,
                        width: f.width as u32,
                        height: f.height as u32,
                    },
                };
                let seed = (self.seed ^ (self.seed >> 32)) as u32;
                let produced = chain.push(
                    gpu,
                    input,
                    Transmission {
                        gain,
                        noise,
                        channel_mhz,
                        seed,
                    },
                );
                self.timings.encode_ms = t.elapsed().as_secs_f32() * 1e3;
                produced
            }
            Backend::Cpu {
                enc,
                dec,
                out,
                signal,
            } => {
                let pic = match input {
                    MuseIn::Rgb(f) => picture_from_rgb(f),
                    MuseIn::Linear(f) => picture_from_linear(f),
                };
                let t = Instant::now();
                let frame = enc.push(&pic);
                self.timings.encode_ms = t.elapsed().as_secs_f32() * 1e3;
                let Some(mut frame) = frame else {
                    return false;
                };
                transmit(&mut self.rng, &mut frame, gain, noise, channel_mhz);
                dec.set_config(decoder_config(p));
                let t = Instant::now();
                *out = dec.decode(&frame);
                self.timings.decode_ms = t.elapsed().as_secs_f32() * 1e3;
                *signal = Some(frame);
                out.is_some()
            }
        }
    }

    /// 最後に復号したフレームを RGBA8 (1122 × 1032 × 4) で `out` に書く
    pub fn read_rgba(&mut self, out: &mut Vec<u8>) {
        match &mut self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Gpu { gpu, chain } => {
                let t = Instant::now();
                *out = chain.dec.read_rgba8(gpu);
                self.timings.decode_ms = t.elapsed().as_secs_f32() * 1e3;
            }
            Backend::Cpu { out: Some(pic), .. } => picture_to_rgba(pic, out),
            Backend::Cpu { out: None, .. } => out.clear(),
        }
    }

    /// 最後に送った信号 (伝送路の後、`.u16` 書き出し用)
    pub fn last_signal(&mut self) -> Option<MuseFrame> {
        match &mut self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Gpu { gpu, chain } => Some(chain.dec.read_signal(gpu)),
            Backend::Cpu { signal, .. } => signal.take(),
        }
    }
}

/// 伝送路: 利得の誤差と白色雑音 (CPU 版)
fn transmit(rng: &mut u64, frame: &mut MuseFrame, gain: f32, noise: f32, channel_mhz: f32) {
    if gain == 1.0 && noise == 0.0 && channel_mhz == 0.0 {
        return;
    }
    let gray = rarvs_muse::format::level::GRAY;
    for line in 0..rarvs_muse::format::LINES_PER_FRAME as usize {
        let start = line * rarvs_muse::format::CLOCKS_PER_LINE as usize;
        let samples = &mut frame.data[start..start + rarvs_muse::format::CLOCKS_PER_LINE as usize];
        for v in samples.iter_mut() {
            *v = gray + (*v - gray) * gain;
        }
        if channel_mhz > 0.0 {
            // Gaussian FIR with a -3 dB point at channel_mhz. At 16.2 MHz,
            // sigma = sqrt(ln 2)/(2*pi*fc); truncate at 4 sigma.
            let sigma = 0.132505 * 16.2 / channel_mhz;
            let radius = (4.0 * sigma).ceil().clamp(1.0, 32.0) as isize;
            let input = samples.to_vec();
            for (i, v) in samples.iter_mut().enumerate() {
                let mut sum = 0.0;
                let mut weight_sum = 0.0;
                for offset in -radius..=radius {
                    let j = (i as isize + offset).clamp(0, input.len() as isize - 1) as usize;
                    let x = offset as f32 / sigma;
                    let weight = (-0.5 * x * x).exp();
                    sum += (input[j] - gray) * weight;
                    weight_sum += weight;
                }
                *v = gray + sum / weight_sum;
            }
        }
        if noise > 0.0 {
            for v in samples {
                *v += noise * gaussian(rng);
            }
        }
    }
}

fn next_u32(rng: &mut u64) -> u32 {
    // xorshift64*
    *rng ^= *rng >> 12;
    *rng ^= *rng << 25;
    *rng ^= *rng >> 27;
    (rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
}

fn gaussian(rng: &mut u64) -> f32 {
    let u1 = (next_u32(rng) as f32 + 1.0) / 4_294_967_296.0;
    let u2 = next_u32(rng) as f32 / 4_294_967_296.0;
    (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
}

/// ハイビジョンの経路: MUSE (送出 → 伝送路 → 受信) と W-VHS (記録 → テープ → 再生) の、有効なものを順に通す。
/// 両方なら MUSE の受信画を W-VHS で録る
pub struct HdChain {
    muse: Option<MuseChain>,
    wvhs: Option<WvhsChain>,
    seed: u64,
    rgba: Vec<u8>,
    /// W-VHS の入力 (フレーム間で使い回す)
    pic: rarvs_wvhs::Picture,
    pub timings: MuseTimings,
}

impl HdChain {
    pub fn new(seed: u64) -> Self {
        Self {
            muse: None,
            wvhs: None,
            seed,
            rgba: Vec::new(),
            pic: rarvs_wvhs::Picture {
                width: 0,
                height: 0,
                data: Vec::new(),
            },
            timings: MuseTimings::default(),
        }
    }

    /// MUSE を GPU で処理している
    pub fn on_gpu(&self) -> bool {
        self.muse.as_ref().is_some_and(MuseChain::on_gpu)
    }

    /// MUSE のエンコーダの先読みで出力が 1 フレーム遅れる
    pub fn delayed(&self) -> bool {
        self.muse.is_some()
    }

    /// 1 フレームを通す。true なら [`Self::read_rgba`] で 1122 × 1032 の RGBA を読める
    pub fn process(&mut self, input: MuseIn<'_>, muse: &MuseParams, wvhs: &WvhsParams) -> bool {
        if !muse.enabled {
            self.muse = None;
        } else if self.muse.is_none() {
            self.muse = Some(MuseChain::new(muse, self.seed));
        }
        if !wvhs.enabled {
            self.wvhs = None;
        } else if self.wvhs.is_none() {
            self.wvhs = Some(WvhsChain::new(wvhs, self.seed));
        }
        self.timings = MuseTimings::default();
        let from_muse = match &mut self.muse {
            Some(m) => {
                if !m.process(input, muse) {
                    return false;
                }
                m.read_rgba(&mut self.rgba);
                self.timings = m.timings;
                true
            }
            None => false,
        };
        let Some(w) = &mut self.wvhs else {
            return from_muse;
        };
        let t = Instant::now();
        let (w0, h0) = FORMAT.size;
        if from_muse {
            picture_from_rgb8_into(&self.rgba, w0, h0, 4, &mut self.pic);
        } else {
            match input {
                MuseIn::Rgb(f) => {
                    picture_from_rgb8_into(&f.data, f.width, f.height, 3, &mut self.pic)
                }
                MuseIn::Linear(f) => {
                    let p = picture_from_linear(f);
                    self.pic = rarvs_wvhs::Picture {
                        width: p.width,
                        height: p.height,
                        data: p.data,
                    };
                }
            }
        }
        w.process(&self.pic, wvhs, &mut self.rgba);
        self.timings.tape_ms = t.elapsed().as_secs_f32() * 1e3;
        true
    }

    /// 最後に通したフレーム (RGBA8, 1122 × 1032)
    pub fn read_rgba(&self, out: &mut Vec<u8>) {
        out.clone_from(&self.rgba);
    }
}

/// プレビュー用の処理スレッド (wasm にはスレッドがない)
#[cfg(not(target_arch = "wasm32"))]
mod worker {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
    use std::sync::{Arc, Mutex};

    /// 復号した 1 フレーム
    pub struct MuseOutput {
        pub rgba: Vec<u8>,
        pub timings: MuseTimings,
        /// GPU で処理した
        pub gpu: bool,
    }

    type Job = (MuseOwnedIn, MuseParams, WvhsParams, u64);

    /// プレビュー用: MUSE の処理を別スレッドで回す。処理中に来たフレームは捨てる
    pub struct MuseWorker {
        tx: Option<SyncSender<Job>>,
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
        pub fn submit(&self, input: MuseOwnedIn, p: &MuseParams, w: &WvhsParams, seed: u64) -> bool {
            self.busy.store(true, Ordering::Release);
            match self
                .tx
                .as_ref()
                .map(|tx| tx.try_send((input, p.clone(), w.clone(), seed)))
            {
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

    fn worker(rx: Receiver<Job>, out: Arc<Mutex<Option<MuseOutput>>>, busy: Arc<AtomicBool>) {
        let mut chain: Option<HdChain> = None;
        while let Ok((input, p, w, seed)) = rx.recv() {
            let c = chain.get_or_insert_with(|| HdChain::new(seed));
            if c.process(input.as_in(), &p, &w) {
                let mut rgba = Vec::new();
                c.read_rgba(&mut rgba);
                *out.lock().unwrap() = Some(MuseOutput {
                    rgba,
                    timings: c.timings,
                    gpu: c.on_gpu(),
                });
            }
            busy.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 色の付いた画像が MUSE を通ってもおおむね同じ色で戻る (雑音・利得誤差あり)。
    /// CPU 版と、GPU が使えれば GPU 版の両方
    #[test]
    fn chain_roundtrip_keeps_colors() {
        for gpu in [false, true] {
            let p = MuseParams {
                enabled: true,
                gpu,
                noise: 0.5,
                gain_error_pct: 5.0,
                channel_mhz: 0.0,
                ..Default::default()
            };
            let mut f = RgbFrame::new(754, 480);
            for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
                let x = i % 754;
                px.copy_from_slice(if x < 377 {
                    &[200, 60, 40]
                } else {
                    &[40, 90, 200]
                });
            }
            let mut chain = MuseChain::new(&p, 1);
            if gpu && !chain.on_gpu() {
                eprintln!("skipped GPU: no adapter");
                continue;
            }
            assert!(!chain.process(MuseIn::Rgb(&f), &p));
            assert!(chain.process(MuseIn::Rgb(&f), &p), "2 フレーム目から出る");
            let mut rgba = Vec::new();
            chain.read_rgba(&mut rgba);
            assert_eq!(rgba.len(), FORMAT.size.0 * FORMAT.size.1 * 4);
            let at = |x: usize| {
                let i = (DECODED_HEIGHT / 2 * DECODED_WIDTH + x) * 4;
                [rgba[i] as i32, rgba[i + 1] as i32, rgba[i + 2] as i32]
            };
            let (l, r) = (at(200), at(900));
            for (got, want) in [(l, [200, 60, 40]), (r, [40, 90, 200])] {
                for c in 0..3 {
                    assert!(
                        (got[c] - want[c]).abs() < 25,
                        "gpu={gpu}: {got:?} vs {want:?}"
                    );
                }
            }
            assert!(chain.last_signal().is_some());
        }
    }
}
