//! 入力 → 経路 → プレビューの 1 回ぶん。デスクトップ版の処理スレッド (`src-tauri/src/engine.rs`) から、
//! 録画・音声・CRT シェーダー・早送りなどの特殊再生を除いたもの。

use crate::camera;
use crate::format::VideoFormat;
use crate::muse::{self, HdChain, MuseIn};
use crate::osd::{RouteOsd, hd_screen, sd_screen};
use crate::route::{Stats, adjust_hd_input, ced_format, ld_format, rgb_to_video, source_aspect, standby_color, video_to_rgba, yiq_to_rgb};
use crate::scope::{self, ScopeField, ScopeRing};
use rarvs_ced::CedSim;
use rarvs_composite::frame::YiqFrame;
use rarvs_composite::pattern::{ColorBarStandard, color_bar_signal, color_bars};
use rarvs_core::aspect;
use rarvs_dvdvideo::{DvdFormat, DvdSim};
use rarvs_ld::{LdDiscType, LdSim};
use rarvs_ntsc::adjust::InputAdjust;
use rarvs_ntsc::pipeline::LdTimecode;
use rarvs_ntsc::{Params, Pipeline, RgbFrame, RgbaFrame, Standard, VideoFrame};
use rarvs_osd::params::OsdTransport;
use rarvs_osd::{SharedDirector, Signals};
use rarvs_vcd::{VcdFormat, VcdSim};
use std::borrow::Cow;
use std::time::Duration;
use web_time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Diagnostic,
    Smpte,
    Ebu,
}

impl Pattern {
    /// 画面に出す入力名 (英訳は画面側の `sourceName`)
    fn name(self) -> &'static str {
        match self {
            Self::Diagnostic => "テストパターン",
            Self::Smpte => "SMPTE カラーバー",
            Self::Ebu => "EBU カラーバー",
        }
    }
}

enum Source {
    Pattern(Pattern),
    Camera,
    Video,
}

enum Picture {
    Rgb(RgbFrame),
    Yiq(YiqFrame),
}

impl Picture {
    fn rgb(&self) -> Cow<'_, RgbFrame> {
        match self {
            Self::Rgb(f) => Cow::Borrowed(f),
            Self::Yiq(f) => Cow::Owned(yiq_to_rgb(f)),
        }
    }
}

/// ディスクの経路。同時に使うのは 1 つだけ
enum Disc {
    Ld(Box<LdSim>, LdTimecode),
    Ced(Box<CedSim>),
    Dvd(Box<DvdSim>),
    Vcd(Box<VcdSim>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiscKind {
    Ld,
    Ced,
    Dvd,
    Vcd,
}

/// 使うディスクの経路 (優先順はデスクトップ版と同じ)
fn disc_kind(p: &Params) -> Option<DiscKind> {
    [(p.ld.enabled, DiscKind::Ld), (p.ced.enabled, DiscKind::Ced), (p.dvd.enabled, DiscKind::Dvd), (p.vcd.enabled, DiscKind::Vcd)]
        .into_iter()
        .find_map(|(on, kind)| on.then_some(kind))
}

/// 変わったらディスクの符号化を作り直す設定か
fn same_coding(a: &Params, b: &Params) -> bool {
    (a.dvd.b_frames, a.dvd.field_motion, a.dvd.video) == (b.dvd.b_frames, b.dvd.field_motion, b.dvd.video)
        && (a.vcd.b_frames, a.vcd.gop_frames, a.vcd.motion_search) == (b.vcd.b_frames, b.vcd.gop_frames, b.vcd.motion_search)
}

impl Disc {
    fn new(kind: DiscKind, tv: &'static Standard) -> Self {
        let (active_width, frame_lines) = tv.image_size();
        let pal = tv.is_pal();
        match kind {
            DiscKind::Ld => Self::Ld(Box::new(LdSim::new(ld_format(tv))), LdTimecode::new(tv)),
            DiscKind::Ced => Self::Ced(Box::new(CedSim::new(ced_format(tv)))),
            DiscKind::Dvd => {
                Self::Dvd(Box::new(DvdSim::new(DvdFormat { active_width, frame_lines, field_rate: tv.field_rate, pal })))
            }
            DiscKind::Vcd => Self::Vcd(Box::new(VcdSim::new(VcdFormat {
                active_width,
                frame_lines,
                field_rate_num: if pal { 50 } else { 60_000 },
                field_rate_den: if pal { 1 } else { 1001 },
                pal,
            }))),
        }
    }

    /// `field` 番目のフィールドを記録・再生した絵
    fn play(&mut self, input: &VideoFrame, field: u64, p: &Params) -> &VideoFrame {
        let (parity, frame) = ((field & 1) as u8, field / 2);
        match self {
            Self::Ld(sim, display) => {
                sim.set_decoder_params(&p.decoder);
                sim.set_cable_params(&p.cable);
                sim.process_with(input, parity, frame, &p.ld, p.seed, |f| display.overlay(f, p))
            }
            Self::Ced(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.set_cable_params(&p.cable);
                sim.process(input, parity, frame, &p.ced, p.seed)
            }
            Self::Dvd(sim) => {
                sim.set_decoder_params(&p.decoder);
                sim.set_cable_params(&p.cable);
                sim.process(input, parity, frame, &p.dvd, p.seed, p.dvd.output)
            }
            Self::Vcd(sim) => sim.process(input, parity, frame, &p.vcd, p.seed),
        }
    }

    fn report(&self, p: &Params, st: &mut Stats) {
        match self {
            Self::Ld(sim, _) => {
                let s = sim.stats();
                st.ld = true;
                st.ld_label = if matches!(p.ld.disc.disc_type, LdDiscType::Cav) {
                    format!("CAV #{}", s.cav_picture)
                } else {
                    format!("CLV {}:{:02}:{:02}", s.clv_hours, s.clv_minutes, s.clv_seconds)
                };
                st.ld_dropouts = s.dropouts;
            }
            Self::Ced(sim) => {
                let s = sim.stats();
                st.ced = true;
                st.ced_label = format!("{:02}", (s.seconds / 60.0) as u32);
                (st.ced_substituted, st.ced_skips, st.ced_kicks) = (s.substituted_percent, s.skips, s.kicks);
            }
            Self::Dvd(sim) => {
                let s = sim.stats();
                st.dvd = true;
                (st.codec_q, st.codec_kbit) = (Some(s.q as f32), Some(s.bits as f32 / 1e3));
            }
            Self::Vcd(sim) => {
                let s = sim.stats();
                st.vcd = true;
                (st.codec_q, st.codec_kbit) = (Some(s.q as f32), Some(s.bits as f32 / 1e3));
            }
        }
    }
}

/// 統計をまとめる区間
struct Window {
    start: Instant,
    /// 進めた回数と、そのうち絵が出た回数
    steps: u32,
    shown: u32,
    /// 各段の処理時間の積算 [ms] (camera, encode, tape, rf, decode, capture)
    ms: [f64; 6],
}

impl Window {
    fn new() -> Self {
        Self { start: Instant::now(), steps: 0, shown: 0, ms: [0.0; 6] }
    }
}

pub struct Engine {
    pub(crate) params: Params,
    pub(crate) stats: Stats,
    pub(crate) scope: ScopeRing,
    pub(crate) director: SharedDirector,
    scope_active: u32,
    pipeline: Pipeline,
    route_osd: RouteOsd,
    adjust: InputAdjust,
    source: Source,
    /// 動画の動作 (再生・スチル・停止)。ほかの入力ではいつも再生
    transport: OsdTransport,
    /// 動画の再生位置と長さ [秒]
    clock: (Option<f64>, Option<f64>),
    pub(crate) audio_levels: Option<[f32; 2]>,
    picture: Picture,
    disc: Option<(DiscKind, Disc)>,
    disc_field: u64,
    hd: Option<HdChain>,
    input: VideoFrame,
    rgba: RgbaFrame,
    converted: RgbaFrame,
    /// 画面へ渡す絵。形式はデスクトップ版の `FrameSlot` と同じ
    frame: Vec<u8>,
    frame_id: u64,
    window: Window,
    stats_interval: Duration,
}

impl Default for Engine {
    fn default() -> Self {
        let params = Params::default();
        let director = SharedDirector::default();
        let mut pipeline = Pipeline::new(params.clone());
        pipeline.set_director(director.clone());
        let picture = Picture::Rgb(color_bars(pipeline.standard()));
        let stats = Stats { source: Pattern::Diagnostic.name().into(), ..Stats::default() };
        Self {
            params,
            stats,
            scope: ScopeRing::default(),
            route_osd: RouteOsd::with_director(director.clone()),
            director,
            scope_active: 0,
            pipeline,
            adjust: InputAdjust::default(),
            source: Source::Pattern(Pattern::Diagnostic),
            transport: OsdTransport::Play,
            clock: (None, None),
            audio_levels: None,
            picture,
            disc: None,
            disc_field: 0,
            hd: None,
            input: VideoFrame::new(0, 0),
            rgba: RgbaFrame::new(0, 0),
            converted: RgbaFrame::new(0, 0),
            frame: Vec::new(),
            frame_id: 0,
            window: Window::new(),
            stats_interval: Duration::from_millis(500),
        }
    }
}

/// いまの土地の時刻 [1970 年からの秒]
fn local_time() -> Option<i64> {
    #[cfg(target_arch = "wasm32")]
    {
        let now = js_sys::Date::new_0();
        Some((now.get_time() / 1e3 - now.get_timezone_offset() * 60.0) as i64)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

impl Engine {
    fn format(&self) -> VideoFormat {
        if self.params.hd() { muse::FORMAT } else { VideoFormat::of(self.params.tv()) }
    }

    /// 1 回ぶんの時間
    pub fn period(&self) -> Duration {
        self.format().period()
    }

    pub fn frame(&self) -> &[u8] {
        &self.frame
    }

    pub fn set_params(&mut self, p: Params) {
        let resized = !std::ptr::eq(p.tv(), self.params.tv()) || p.hd() != self.params.hd();
        if resized || !same_coding(&p, &self.params) {
            self.disc = None;
        }
        if !p.hd() {
            self.hd = None;
        }
        self.params = p.clone();
        self.pipeline.set_params(p);
        if resized || self.stopped() {
            self.draw_source();
        }
    }

    pub fn set_menu(&mut self, markup: Option<String>) {
        self.route_osd.set_menu(markup.clone());
        self.pipeline.set_menu(markup);
    }

    pub fn set_stats_interval(&mut self, ms: u32) {
        self.stats_interval = Duration::from_millis(ms.clamp(20, 5000) as u64);
    }

    pub fn set_scope_active(&mut self, active: bool, bit: u32) {
        if active {
            self.scope_active |= bit;
        } else {
            self.scope_active &= !bit;
        }
        if self.scope_active == 0 {
            self.scope.clear();
        }
    }

    pub fn open_pattern(&mut self, pattern: Pattern) {
        self.open(Source::Pattern(pattern), pattern.name().into());
    }

    pub fn open_camera(&mut self, name: String) {
        self.open(Source::Camera, format!("カメラ: {name}"));
    }

    pub fn open_video(&mut self, name: String) {
        self.open(Source::Video, format!("動画: {name}"));
    }

    fn open(&mut self, source: Source, name: String) {
        self.source = source;
        self.stats.source = name;
        self.stats.error = None;
        (self.transport, self.clock) = (OsdTransport::Play, (None, None));
        self.draw_source();
    }

    pub fn set_playback(&mut self, mode: &str, position: f64, duration: f64) {
        if !matches!(self.source, Source::Video) {
            return;
        }
        let stopped = self.stopped();
        self.transport = match mode {
            "still" => OsdTransport::Still,
            "stop" => OsdTransport::Stop,
            _ => OsdTransport::Play,
        };
        self.clock = (Some(position), Some(duration).filter(|d| d.is_finite()));
        if !stopped && self.stopped() {
            self.draw_source();
        }
    }

    fn stopped(&self) -> bool {
        matches!(self.transport, OsdTransport::Stop)
    }

    pub fn delayed(&self) -> bool {
        self.hd.as_ref().is_some_and(HdChain::delayed)
    }

    pub fn camera_ended(&mut self) {
        if matches!(self.source, Source::Camera) {
            self.open_pattern(Pattern::Diagnostic);
            self.stats.error = Some("カメラの映像が止まりました".into());
        }
    }

    pub fn picture_size(&self, camera: (usize, usize)) -> (usize, usize) {
        camera::placed_size(camera, &self.params.source, &self.format())
    }

    pub fn push_picture(&mut self, rgba: &[u8], size: (usize, usize)) {
        if matches!(self.source, Source::Pattern(_)) || self.stopped() {
            return;
        }
        let fmt = self.format();
        if let Picture::Rgb(f) = &mut self.picture {
            camera::place(rgba, size, &self.params.source, &fmt, f);
        }
    }

    /// テストパターンをいまの大きさで描く。カメラと動画は次の絵が届くまで黒 (停止中はその画面) にする
    fn draw_source(&mut self) {
        let tv = self.params.tv();
        self.picture = match self.source {
            Source::Camera | Source::Video => {
                let (w, h) = self.format().size;
                let mut blank = RgbFrame::new(w, h);
                if self.stopped() {
                    let color = standby_color(&self.params);
                    blank.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&color));
                }
                Picture::Rgb(blank)
            }
            // コンポジット信号で作るカラーバーは、ハイビジョンの経路では使えない
            Source::Pattern(Pattern::Smpte) if !self.params.hd() => {
                Picture::Yiq(color_bar_signal(tv, ColorBarStandard::Smpte))
            }
            Source::Pattern(Pattern::Ebu) if !self.params.hd() => Picture::Yiq(color_bar_signal(tv, ColorBarStandard::Ebu)),
            Source::Pattern(_) => Picture::Rgb(color_bars(tv)),
        };
    }

    /// 1 回ぶん進める。新しい絵ができたら true
    pub fn step(&mut self) -> bool {
        if self.params.osd.enabled {
            let signals = Signals {
                transport: self.transport,
                recording: false,
                tracking: false,
                position: self.clock.0,
                duration: self.clock.1,
                audio: self.audio_levels,
                now: local_time(),
            };
            self.director.lock().unwrap().drive(&self.params.osd, signals, self.period().as_secs_f64());
        }
        let shown = if self.params.hd() { self.step_hd() } else { self.step_field() };
        self.window.steps += 1;
        self.window.shown += shown as u32;
        self.report();
        shown
    }

    /// MUSE / W-VHS
    fn step_hd(&mut self) -> bool {
        let p = &self.params;
        let Picture::Rgb(picture) = &self.picture else { return false };
        self.route_osd.begin(p, hd_screen((picture.width, picture.height)), hd_screen(muse::FORMAT.size), None, self.audio_levels);
        let mut input = adjust_hd_input(&mut self.adjust, MuseIn::Rgb(picture), &p.input);
        self.route_osd.burn_hd_input(&mut input);
        let chain = self.hd.get_or_insert_with(|| HdChain::new(p.seed));
        let ready = chain.process(input.as_in(), &p.muse, &p.wvhs);
        let t = chain.timings;
        for (sum, ms) in self.window.ms[1..].iter_mut().zip([t.encode_ms, t.tape_ms, 0.0, t.decode_ms]) {
            *sum += ms as f64;
        }
        if !ready {
            return false;
        }
        chain.read_rgba(&mut self.rgba.data);
        (self.rgba.width, self.rgba.height) = muse::FORMAT.size;
        self.route_osd.burn_output(&mut self.rgba.data);
        self.show(aspect::SIXTEEN_NINE);
        true
    }

    fn step_field(&mut self) -> bool {
        let p = &self.params;
        let tv = p.tv();
        let kind = disc_kind(p);
        if self.disc.as_ref().map(|d| d.0) != kind {
            self.disc = kind.map(|k| (k, Disc::new(k, tv)));
            self.disc_field = 0;
        }
        if let Some((_, disc)) = &mut self.disc {
            let screen = sd_screen(tv, source_aspect(p));
            self.route_osd.begin(p, screen, screen, None, self.audio_levels);
            rgb_to_video(&self.picture.rgb(), &mut self.input);
            self.route_osd.burn_input(&mut self.input);
            let t = Instant::now();
            video_to_rgba(disc.play(&self.input, self.disc_field, p), &mut self.rgba);
            self.window.ms[1] += t.elapsed().as_secs_f64() * 1e3;
            self.disc_field += 1;
            self.route_osd.burn_output(&mut self.rgba.data);
        } else {
            self.pipeline.set_audio_levels(self.audio_levels);
            let out = match &self.picture {
                Picture::Rgb(f) => self.pipeline.process_field(f),
                Picture::Yiq(f) => self.pipeline.process_field_yiq(f),
            };
            self.rgba.clone_from(out);
            let t = self.pipeline.timings;
            for (sum, d) in self.window.ms.iter_mut().zip([t.input + t.camera, t.encode, t.tape, t.rf, t.decode, t.capture]) {
                *sum += d.as_secs_f64() * 1e3;
            }
        }
        self.show(source_aspect(&self.params));
        self.keep_signal();
        true
    }

    /// `rgba` を最終画面の縦横比にして、画面へ渡す形にする
    fn show(&mut self, source: (u32, u32)) {
        let conv = aspect::convert(&self.rgba, source, self.params.output.screen(), &mut self.converted);
        let out = conv.frame(&self.rgba, &self.converted);
        self.frame_id += 1;
        self.frame.clear();
        self.frame.extend_from_slice(&self.frame_id.to_le_bytes());
        for v in [out.width as u32, out.height as u32, conv.aspect.0, conv.aspect.1] {
            self.frame.extend_from_slice(&v.to_le_bytes());
        }
        self.frame.extend_from_slice(&out.data);
    }

    /// オシロスコープ・生信号ビューを開いているあいだ、コンポジット信号を残す
    fn keep_signal(&mut self) {
        if self.scope_active == 0 {
            return;
        }
        let want = self.scope_active & scope::WANT_RECEIVER != 0;
        let (field, receiver) = match &self.disc {
            None => (self.pipeline.composite(), want.then(|| self.pipeline.receiver_signals())),
            Some((_, Disc::Ld(sim, _))) => (sim.composite(), want.then(|| sim.receiver_signals())),
            Some((_, Disc::Ced(sim))) => (sim.composite(), want.then(|| sim.receiver_signals())),
            Some(_) => return,
        };
        self.scope.push(ScopeField::from_field(self.frame_id, field).with_receiver(receiver.flatten()));
    }

    fn report(&mut self) {
        let el = self.window.start.elapsed();
        if el < self.stats_interval {
            return;
        }
        let w = std::mem::replace(&mut self.window, Window::new());
        let n = w.steps.max(1) as f64;
        let [camera, encode, tape, rf, decode, capture] = w.ms.map(|v| (v / n) as f32);
        let hd = self.params.hd();
        let mut st = Stats {
            source: std::mem::take(&mut self.stats.source),
            error: self.stats.error.take(),
            fields_per_sec: w.steps as f32 / el.as_secs_f32(),
            camera_ms: camera,
            encode_ms: encode,
            tape_ms: tape,
            rf_ms: rf,
            decode_ms: decode,
            capture_ms: capture,
            muse: hd,
            muse_fps: if hd { w.shown as f32 / el.as_secs_f32() } else { 0.0 },
            ..Stats::default()
        };
        match &self.disc {
            _ if hd => {}
            Some((_, disc)) => disc.report(&self.params, &mut st),
            None => {
                let codec = self.pipeline.codec_stats();
                (st.codec_q, st.codec_kbit) = (codec.map(|c| c.q), codec.map(|c| c.bits as f32 / 1e3));
            }
        }
        self.stats = st;
    }
}
