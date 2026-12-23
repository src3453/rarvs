//! ビデオデッキ。ボタンと機構の状態を 1 フィールドずつ進める。
//!
//! 走行・ヘッドの軌跡・トラッキングは `rarvs-tape` のモデルがそのまま動く。ここにあるのは、その外側の
//! カセットの出し入れ、テープの装填、早巻き、カウンタ、画面表示。

use crate::library::{Library, Loaded, Speed, now};
use crate::media::{FIELD_RATE, HEIGHT, Reel, WIDTH, sample_at};
use crate::sound::MechanismSound;
use rarvs_decksound::assets::Shot;
use rarvs_decksound::layers::Motion;
use rarvs_fx::audio::AudioProcessor;
use rarvs_ntsc::params::{AudioMode, Connection, Params};
use rarvs_ntsc::{Pipeline, RgbFrame};
use rarvs_tape::deck::{Deck as Transport, TapeMode, TapeScan, TapeSpeed};
use rarvs_tape::tracking::{Tracking, rf_profile};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, mpsc};

/// 早巻きの速さの上限 [倍] と、そこまで上がる時間 [秒]
const WIND_SPEED: f64 = 110.0;
const WIND_RAMP_S: f64 = 1.6;
/// 録画されていないテープと分かってから、青い画面に切り替えるまで [フィールド]
const MUTE_AFTER: u32 = 55;
/// スチルのまま放っておくと、テープを守るために止まる [フィールド]
const STILL_LIMIT: u32 = 60 * 60 * 5;
/// 画面表示を出しておく長さ [フィールド]
const OSD_FIELDS: u32 = 240;
const BLUE: [u8; 3] = [16, 24, 192];
/// 録画されていない部分の RF レベル
const NO_RF: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Power,
    Play,
    Stop,
    Pause,
    Ff,
    Rew,
    Eject,
    TrackUp,
    TrackDown,
    Reset,
    Display,
}

/// カセットと機構の状態
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// カセットなし
    Empty,
    /// 口から出ている (取り出せる)
    Out,
    /// 引き込んでいる。残りフィールド
    Inserting(u32),
    /// 中にあり、テープはカセットに収まっている
    Stop,
    /// テープを引き出してドラムに巻いている。残りフィールドと、巻き終えた後の動作
    Threading(u32, TapeMode),
    /// ドラムに巻かれて走っている (動作は `transport` が持つ)
    Run,
    /// テープをカセットに戻している。残りフィールドと、戻した後の動作
    Unthreading(u32, After),
    /// 早巻き。向き
    Wind(i8),
    Ejecting(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Stop,
    Rewind,
    Eject,
    PowerOff,
}

/// デッキの映像出力
#[derive(Debug, PartialEq)]
pub enum Output {
    /// 信号なし (電源が入っていない)
    Dead,
    /// デッキが作る一色の画面
    Color([u8; 3]),
    /// `frame` に並べた、テープから読んだ画像
    Tape,
}

/// 画面に送る状態
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeckStatus {
    pub power: bool,
    pub tape: Option<String>,
    pub mode: &'static str,
    /// カセットの位置 (0 = 口から出ている、1 = 下りて収まった)
    pub carriage: f32,
    /// テープを引き出した量 (0 = カセットの中、1 = ドラムに巻かれた)
    pub thread: f32,
    /// テープの速さ [倍]
    pub speed: f32,
    pub drum: bool,
    /// 巻き位置 (0..1) と、テープ全体の長さ [秒]
    pub wound: f32,
    pub seconds: f32,
    /// カウンタ [秒]
    pub counter: i32,
    pub remain: i32,
    /// 蛍光表示管に出すもの: 0 = カウンタ、1 = 残り、2 = 時計
    pub display: u8,
    pub tracking: f32,
    pub searching: bool,
    pub ep: bool,
    pub hifi: bool,
}

/// デバッグ表示に出す、機構の内側の値
#[derive(Debug, Serialize)]
pub struct DeckProbe {
    /// テープの位置 [トラック]
    pub track: f64,
    pub locked: bool,
    /// トラッキングのずれ [トラック幅]
    pub offset: f32,
    /// 直前の走査の RF レベルの平均 (1 = 正常)。走っていなければ None
    pub rf: Option<f32>,
    pub wear: Option<f32>,
    /// 動画ファイルを先読みできている長さ [秒]
    pub ahead: Option<f64>,
}

struct Tape {
    id: String,
    reel: Reel,
    wear: f32,
    protected: bool,
    ep: bool,
    counter_zero: f64,
}

pub struct Deck {
    library: Arc<Mutex<Library>>,
    loader: Option<(String, mpsc::Receiver<Result<Loaded, String>>)>,
    pub power: bool,
    phase: Phase,
    tape: Option<Tape>,
    transport: Transport,
    tracking: Tracking,
    manual: f32,
    /// 早巻きの速さ [倍] (向き付き)
    wind: f64,
    display: u8,
    osd: Option<(String, u32)>,
    unrecorded: u32,
    still: u32,
    fields: u64,
    pub pipeline: Pipeline,
    audio: Option<AudioProcessor>,
    /// 音声の読み出し位置 [サンプル]
    cursor: i64,
    pub sound: MechanismSound,
    frame: RgbFrame,
    scan: TapeScan,
    pub message: Option<String>,
}

fn fields(shot: Shot) -> u32 {
    (shot.seconds() as f64 * FIELD_RATE) as u32
}

fn clock(seconds: i32) -> String {
    let s = seconds.unsigned_abs();
    format!("{}{}:{:02}:{:02}", if seconds < 0 { "-" } else { " " }, s / 3600, s / 60 % 60, s % 60)
}

/// テープの状態から、録画・再生の経路の設定を作る
fn tape_params(wear: f32, fade: f32, speed: Speed, seed: i32) -> Params {
    let ep = speed == Speed::Ep;
    let knobs = rarvs_ffi::knobs::Knobs {
        wear: (wear * 0.8) as f64,
        noise: (4.0 + wear * 0.4 + if ep { 14.0 } else { 0.0 }) as f64,
        shake: (5.0 + wear * 0.32 + if ep { 8.0 } else { 0.0 }) as f64,
        fade: fade as f64,
        seed,
        ..Default::default()
    };
    let mut p = rarvs_ffi::knobs::build(&knobs).expect("上書きのない設定");
    p.deck.tracking_shift = 0.75;
    p.deck.auto_tracking_s = 3.0;
    if ep {
        p.deck.tape_speed = TapeSpeed::Ep;
        p.tape.luma_bw_mhz *= 0.85;
    }
    p.audio.mode = AudioMode::Hifi;
    p.audio.hiss_db = -50.0;
    p
}

impl Deck {
    pub fn new(library: Arc<Mutex<Library>>) -> Self {
        Self {
            library,
            loader: None,
            power: false,
            phase: Phase::Empty,
            tape: None,
            transport: Transport::new(0.0, false),
            tracking: Tracking::default(),
            manual: 0.0,
            wind: 0.0,
            display: 2,
            osd: None,
            unrecorded: 0,
            still: 0,
            fields: 0,
            pipeline: Pipeline::new(tape_params(0.0, 0.0, Speed::Sp, 0)),
            audio: None,
            cursor: 0,
            sound: MechanismSound::new(),
            frame: RgbFrame::new(WIDTH, HEIGHT),
            scan: TapeScan::default(),
            message: None,
        }
    }

    // ---- カセットの出し入れ ----

    /// 棚のテープを口に差し込む
    pub fn insert(&mut self, id: &str) {
        if self.phase == Phase::Empty && self.loader.is_none() {
            self.swap(id);
        }
    }

    /// 何が入っていても、すぐにこのテープと入れ替える。読めるまでは、前のテープがそのまま動く
    pub fn swap(&mut self, id: &str) {
        let (tx, rx) = mpsc::channel();
        let (library, key) = (self.library.clone(), id.to_owned());
        std::thread::spawn(move || {
            // 受け手がもういなければ、捨ててよい
            let _ = tx.send(Library::load(&library, &key));
        });
        self.loader = Some((id.to_owned(), rx));
    }

    /// 口から出ているカセットを抜き取る
    pub fn take(&mut self) {
        if self.phase == Phase::Out {
            self.remember();
            self.tape = None;
            self.phase = Phase::Empty;
        }
    }

    fn pull_in(&mut self) {
        self.power = true;
        self.sound.play(Shot::Insert);
        self.phase = Phase::Inserting(fields(Shot::Insert));
        if let Some(t) = &mut self.tape {
            t.counter_zero = self.transport.position();
        }
        self.display = 0;
    }

    fn receive(&mut self) {
        let Some((_, rx)) = &self.loader else { return };
        let loaded = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("テープを読めません".to_owned()),
            Ok(r) => r,
        };
        self.loader = None;
        match loaded {
            Err(e) => self.message = Some(e),
            Ok(mut l) => {
                self.remember();
                // 同じテープの入れ直しなら、読んでいるあいだに進んだぶんも引き継ぐ
                if let Some(t) = self.tape.as_ref().filter(|t| t.id == l.id) {
                    (l.memory.pos, l.memory.wear) = (self.transport.position(), t.wear);
                }
                (self.wind, self.osd) = (0.0, None);
                let pos = l.memory.pos.clamp(0.0, l.reel.end() - 2.0);
                let connection = self.pipeline.params().output.connection;
                self.pipeline.set_params(tape_params(l.memory.wear, l.fade, l.speed, l.seed));
                self.connect(connection);
                self.transport = Transport::new(pos, false);
                self.transport.set_mode(TapeMode::Stop);
                self.tape = Some(Tape { id: l.id, reel: l.reel, wear: l.memory.wear, protected: l.protected, ep: l.speed == Speed::Ep, counter_zero: pos });
                self.audio = None;
                self.pull_in();
            }
        }
    }

    /// 入っているテープと、読んでいる途中のテープ
    pub fn tapes(&self) -> Vec<String> {
        let loading = self.loader.as_ref().map(|l| l.0.clone());
        self.tape.as_ref().map(|t| t.id.clone()).into_iter().chain(loading).collect()
    }

    /// 巻き位置と傷みを書き留める
    pub fn remember(&mut self) {
        let Some(t) = &self.tape else { return };
        let (pos, wear) = (self.transport.position(), t.wear);
        self.library.lock().unwrap().update(&t.id, |m| (m.pos, m.wear, m.used) = (pos, wear, now()));
    }

    // ---- ボタン ----

    pub fn press(&mut self, b: Button) {
        if b == Button::Power {
            self.power = !self.power;
            if self.power {
                self.sound.clunk();
                self.show(None);
            } else if self.phase == Phase::Run || matches!(self.phase, Phase::Threading(..)) {
                self.unthread(After::PowerOff);
            } else if let Phase::Wind(_) = self.phase {
                self.phase = Phase::Stop;
                self.sound.clunk();
            }
            return;
        }
        if b == Button::Eject {
            // 電源が切れていても、カセットだけは出てくる
            match self.phase {
                Phase::Stop | Phase::Wind(_) => self.eject(),
                Phase::Run | Phase::Threading(..) => self.unthread(After::Eject),
                // 口から出ているカセットは、もう一度押すと引き込む
                Phase::Out => self.pull_in(),
                _ => {}
            }
            return;
        }
        if !self.power {
            return;
        }
        match b {
            Button::Play if self.phase == Phase::Out => self.pull_in(),
            Button::Play => self.go(TapeMode::Play),
            Button::Pause => match (self.phase, self.transport.mode()) {
                (Phase::Run, TapeMode::Still) => self.go(TapeMode::Play),
                (Phase::Run | Phase::Threading(..), _) => self.go(TapeMode::Still),
                _ => {}
            },
            Button::Ff | Button::Rew => {
                let forward = b == Button::Ff;
                match self.phase {
                    Phase::Run => self.go(if forward { TapeMode::Cue } else { TapeMode::Review }),
                    Phase::Stop | Phase::Wind(_) => self.wind(if forward { 1 } else { -1 }),
                    _ => {}
                }
            }
            Button::Stop => match self.phase {
                Phase::Run | Phase::Threading(..) => self.unthread(After::Stop),
                Phase::Wind(_) => {
                    self.sound.clunk();
                    self.phase = Phase::Stop;
                    self.remember();
                    self.show(Some("STOP ■"));
                }
                _ => {}
            },
            Button::TrackUp | Button::TrackDown => {
                let step = if b == Button::TrackUp { 0.05 } else { -0.05 };
                self.manual = (self.manual + step).clamp(-1.0, 1.0);
                let at = ((self.manual + 1.0) * 10.0).round() as usize;
                let bar: String = (0..21).map(|i| if i == at { '■' } else { '-' }).collect();
                self.osd = Some((format!("TRACKING\n{bar}"), OSD_FIELDS));
            }
            Button::Reset => {
                let pos = self.transport.position();
                if let Some(t) = &mut self.tape {
                    t.counter_zero = pos;
                }
            }
            Button::Display => self.display = (self.display + 1) % 3,
            Button::Power | Button::Eject => {}
        }
    }

    fn show(&mut self, text: Option<&str>) {
        self.osd = text.map(|t| (t.to_owned(), OSD_FIELDS));
    }

    fn go(&mut self, mode: TapeMode) {
        self.show(Some(match mode {
            TapeMode::Play => "PLAY ▶",
            TapeMode::Cue => "FF ▶▶",
            TapeMode::Review => "REW ◀◀",
            TapeMode::Still => "PAUSE",
            TapeMode::Stop => "STOP ■",
        }));
        match self.phase {
            Phase::Stop | Phase::Wind(_) => {
                self.sound.play(Shot::Load);
                self.phase = Phase::Threading(fields(Shot::Load), mode);
            }
            Phase::Threading(left, _) => self.phase = Phase::Threading(left, mode),
            Phase::Run if self.transport.mode() != mode => {
                self.sound.clunk();
                // スチルからの再開では位相が保たれる
                if mode == TapeMode::Play && self.transport.mode() != TapeMode::Still {
                    let p = self.pipeline.params();
                    self.tracking.disturb(&p.deck, p.seed);
                }
                self.transport.set_mode(mode);
            }
            _ => self.osd = None,
        }
    }

    fn start(&mut self, mode: TapeMode) {
        self.phase = Phase::Run;
        self.transport = Transport::new(self.transport.position(), false);
        self.transport.set_mode(mode);
        (self.unrecorded, self.still) = (0, 0);
        let p = self.pipeline.params();
        self.tracking.disturb(&p.deck, p.seed);
        if let Some(t) = &self.tape {
            self.library.lock().unwrap().update(&t.id, |m| m.plays += 1);
        }
        let mut env = p.audio_env();
        if let Some(v) = &mut env.video {
            v.start_field = self.pipeline.field_index();
        }
        self.audio = Some(AudioProcessor::new(&p.audio, &env, 48_000));
    }

    fn unthread(&mut self, after: After) {
        // 引き出している途中なら、引き出したぶんだけ戻す
        let total = fields(Shot::Unload);
        let left = (total as f32 * self.threaded()).ceil() as u32;
        self.sound.play(Shot::Unload);
        self.transport.set_mode(TapeMode::Stop);
        self.phase = Phase::Unthreading(left.max(1), after);
        self.remember();
        match after {
            After::Rewind => self.show(Some("REW ◀◀")),
            _ => self.show(Some("STOP ■")),
        }
    }

    fn wind(&mut self, dir: i8) {
        self.show(Some(if dir > 0 { "FF ▶▶" } else { "REW ◀◀" }));
        if self.phase != Phase::Wind(dir) {
            self.sound.clunk();
            self.phase = Phase::Wind(dir);
        }
    }

    fn eject(&mut self) {
        self.sound.play(Shot::Eject);
        self.phase = Phase::Ejecting(fields(Shot::Eject));
        self.osd = None;
        self.remember();
    }

    // ---- 1 フィールド ----

    pub fn step(&mut self) {
        self.fields += 1;
        self.receive();
        let end = self.tape.as_ref().map_or(0.0, |t| t.reel.end());
        self.phase = match self.phase {
            Phase::Inserting(0) => {
                if self.tape.as_ref().is_some_and(|t| t.protected) {
                    // つめの折れたテープは、入れるとそのまま再生が始まる
                    self.phase = Phase::Stop;
                    self.go(TapeMode::Play);
                    self.phase
                } else {
                    Phase::Stop
                }
            }
            Phase::Inserting(n) => Phase::Inserting(n - 1),
            Phase::Ejecting(0) => Phase::Out,
            Phase::Ejecting(n) => Phase::Ejecting(n - 1),
            Phase::Threading(0, mode) => {
                let pos = self.transport.position();
                if self.tape.as_ref().is_some_and(|t| t.reel.ready(pos)) {
                    self.start(mode);
                    Phase::Run
                } else {
                    self.phase
                }
            }
            Phase::Threading(n, mode) => Phase::Threading(n - 1, mode),
            Phase::Unthreading(0, after) => {
                self.audio = None;
                self.phase = Phase::Stop;
                match after {
                    After::Rewind => self.phase = Phase::Wind(-1),
                    After::Eject => self.eject(),
                    After::Stop | After::PowerOff => {}
                }
                self.phase
            }
            Phase::Unthreading(n, after) => Phase::Unthreading(n - 1, after),
            p => p,
        };
        self.step_wind(end);
        if let Some(t) = &mut self.tape {
            let velocity = if self.phase == Phase::Run { self.transport.velocity() } else { 0.0 };
            // 早巻きの途中は、止まる場所が決まるまで読まない
            if !matches!(self.phase, Phase::Wind(_) | Phase::Out) {
                t.reel.request(self.transport.position(), velocity);
            }
        }
        if self.phase == Phase::Run {
            self.run(end);
        }
        if let Some((_, left)) = &mut self.osd {
            *left -= 1;
            if *left == 0 {
                self.osd = None;
            }
        }
        if self.fields.is_multiple_of(600) {
            self.remember();
        }
    }

    fn step_wind(&mut self, end: f64) {
        let target = if let Phase::Wind(d) = self.phase { d as f64 * WIND_SPEED } else { 0.0 };
        let (pos, step) = (self.transport.position(), WIND_SPEED / (WIND_RAMP_S * FIELD_RATE));
        if target != 0.0 {
            // 端の手前では、当たらないように緩める
            let room = if target > 0.0 { end - pos } else { pos };
            let limit = (2.0 * step * room.max(0.0)).sqrt().max(2.0);
            let want = target.signum() * target.abs().min(limit);
            self.wind += (want - self.wind).clamp(-step * 1.5, step * 1.5);
            let next = (pos + self.wind).clamp(0.0, end);
            self.transport.seek(next);
            if (next <= 0.0 && target < 0.0) || (next >= end && target > 0.0) {
                self.sound.clunk();
                self.phase = Phase::Stop;
                self.show(Some("STOP ■"));
                self.remember();
            }
        } else {
            self.wind = 0.0;
        }
    }

    fn run(&mut self, end: f64) {
        let mode = self.transport.mode();
        let pos = self.transport.position();
        // テープの端: 先端まで来たら自動で巻き戻し、頭まで戻ったら再生に移る
        if pos >= end - 4.0 && matches!(mode, TapeMode::Play | TapeMode::Cue) {
            return self.unthread(After::Rewind);
        }
        if pos <= 0.0 && mode == TapeMode::Review && self.transport.velocity() < 0.0 {
            self.go(TapeMode::Play);
        }
        self.still = if mode == TapeMode::Still { self.still + 1 } else { 0 };
        if self.still > STILL_LIMIT {
            return self.unthread(After::Stop);
        }

        let p = self.pipeline.params();
        let (std, seed) = (self.pipeline.standard(), p.seed);
        let mut deck = p.deck.clone();
        deck.tracking = self.manual;
        self.tracking.step(&deck, seed, std.field_rate, mode == TapeMode::Play);
        let offset = self.tracking.offset();
        // 通常再生のずれは RF レベルの側で、それ以外はヘッドの軌跡の側で掛ける
        let play = mode == TapeMode::Play;
        let rf = if play { rf_profile(&deck, offset, std.raster_lines) } else { Vec::new() };
        deck.tracking = if play { 0.0 } else { offset };
        let parity = (self.fields & 1) as u8;
        let scan = self.transport.step(&deck, std, parity, p.transport.head_switch_lines, seed);
        self.scan = scan.tape;
        self.pipeline.set_tracking(rf);

        let Some(t) = &mut self.tape else { return };
        if t.reel.recorded(pos) {
            self.unrecorded = 0;
        } else {
            self.unrecorded += 1;
            self.scan.rf.fill(NO_RF);
        }
        // 再生するたびに少しずつ傷む。スチルは同じ所をこするので早い
        t.wear = (t.wear + if mode == TapeMode::Still { 1.2e-4 } else { 2.2e-5 }).min(100.0);
    }

    /// この走査の映像出力。`composite` が偽なら (テレビに出ていなければ) 絵は作らない
    pub fn output(&mut self) -> Output {
        if !self.power {
            return Output::Dead;
        }
        let blank = self.unrecorded > MUTE_AFTER && self.transport.mode() == TapeMode::Play;
        if self.phase != Phase::Run || blank {
            return Output::Color(BLUE);
        }
        if let Some(t) = &mut self.tape {
            t.reel.compose(&self.scan.lines, &mut self.frame);
        }
        Output::Tape
    }

    /// テレビへの出し方 (コンポジット / S 映像) を変える
    pub fn connect(&mut self, connection: Connection) {
        let mut p = self.pipeline.params().clone();
        p.output.connection = connection;
        self.pipeline.set_params(p);
    }

    /// 映像を信号に通す。`wired` が偽なら線が抜けていて、受像機には何も届かない
    pub fn picture(&mut self, wired: bool) -> &rarvs_ntsc::RgbaFrame {
        let menu = self.menu().filter(|_| wired);
        self.pipeline.set_menu(menu);
        let color = match self.output() {
            _ if !wired => Some([0; 3]),
            Output::Dead => Some([0; 3]),
            Output::Color(c) => Some(c),
            Output::Tape => None,
        };
        // 走査の偶奇を、出力するフィールドに合わせる
        if let Some(c) = color {
            self.pipeline.set_tape_scan(None);
            return self.pipeline.process_standby(c);
        }
        self.pipeline.set_tape_scan(Some(self.scan.clone()));
        let frame = std::mem::replace(&mut self.frame, RgbFrame::new(1, 1));
        self.pipeline.process_field(&frame);
        self.frame = frame;
        self.pipeline.output()
    }

    /// 次の走査が、信号の処理と同じ偶奇のフィールドになるようにする
    pub fn align(&mut self) {
        if (self.fields + 1) & 1 != self.pipeline.field_index() & 1 {
            self.fields += 1;
        }
    }

    /// 映像に重ねる文字
    fn menu(&self) -> Option<String> {
        if !self.power {
            return None;
        }
        let shadow = |s: &str| format!("<edge=black>{s}</edge>");
        let mut out = String::new();
        let standby = self.phase != Phase::Run;
        if let Some((text, _)) = &self.osd {
            for (i, line) in text.lines().enumerate() {
                out += &format!("<pos=64,{}>{}\n", 52 + i * 34, shadow(line));
            }
        } else if self.phase == Phase::Empty && self.loader.is_none() {
            out += &format!("<pos=64,52>{}\n", shadow("NO TAPE"));
        }
        if self.tape.is_some() && (standby || self.osd.is_some()) {
            out += &format!("<pos=64,404>{}\n", shadow(&format!("{}  {}", if self.ep() { "EP" } else { "SP" }, clock(self.counter()))));
        }
        (!out.is_empty()).then_some(out)
    }

    /// テープの音声 (ステレオ) を 1 フィールドぶん作る
    pub fn tape_audio(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let Some(p) = &mut self.audio else { return };
        let audible = self.phase == Phase::Run && self.transport.locked() && self.unrecorded == 0;
        if audible && let Some(t) = &self.tape {
            let at = sample_at(self.transport.position());
            if (at - self.cursor).abs() > 2400 {
                self.cursor = at;
            }
            t.reel.audio(self.cursor, out);
            self.cursor += out.len() as i64 / 2;
        }
        p.process(out);
        if !audible {
            // 特殊再生と停止のあいだは、デッキが音を切る
            out.fill(0.0);
        }
    }

    pub fn mechanism_audio(&mut self, out: &mut [f32]) {
        let s = self.pipeline.standard();
        let motion = Motion {
            drum: self.drum(),
            velocity: if self.phase == Phase::Run { self.transport.velocity() as f32 } else { 0.0 },
            drum_hz: s.field_rate / 2.0,
            field_lines: s.total_lines_per_field as f32,
            track_shift: self.pipeline.params().deck.tape_speed.alignment(),
        };
        self.sound.render(&motion, (self.wind.abs() / WIND_SPEED) as f32, out);
    }

    fn drum(&self) -> bool {
        matches!(self.phase, Phase::Run | Phase::Threading(..))
    }

    fn threaded(&self) -> f32 {
        match self.phase {
            Phase::Threading(n, _) => 1.0 - n as f32 / fields(Shot::Load) as f32,
            Phase::Run => 1.0,
            Phase::Unthreading(n, _) => n as f32 / fields(Shot::Unload) as f32,
            _ => 0.0,
        }
    }

    fn ep(&self) -> bool {
        self.tape.as_ref().is_some_and(|t| t.ep)
    }

    fn counter(&self) -> i32 {
        let zero = self.tape.as_ref().map_or(0.0, |t| t.counter_zero);
        ((self.transport.position() - zero) / FIELD_RATE) as i32
    }

    pub fn probe(&self) -> DeckProbe {
        let track = self.transport.position();
        let running = self.phase == Phase::Run;
        let rf = &self.scan.rf;
        DeckProbe {
            track,
            locked: running && self.transport.locked(),
            offset: self.tracking.offset(),
            rf: (running && !rf.is_empty()).then(|| rf.iter().sum::<f32>() / rf.len() as f32),
            wear: self.tape.as_ref().map(|t| t.wear),
            ahead: self.tape.as_ref().and_then(|t| t.reel.ahead(track)),
        }
    }

    pub fn status(&self) -> DeckStatus {
        let end = self.tape.as_ref().map_or(1.0, |t| t.reel.end());
        let pos = self.transport.position();
        DeckStatus {
            power: self.power,
            tape: self.tape.as_ref().map(|t| t.id.clone()).or_else(|| self.loader.as_ref().map(|l| l.0.clone())),
            mode: match self.phase {
                Phase::Empty if self.loader.is_some() => "loading",
                Phase::Empty => "empty",
                Phase::Out => "out",
                Phase::Inserting(_) => "insert",
                Phase::Stop => "stop",
                Phase::Threading(..) => "thread",
                Phase::Unthreading(..) => "unthread",
                Phase::Wind(d) if d > 0 => "ff",
                Phase::Wind(_) => "rew",
                Phase::Ejecting(_) => "eject",
                Phase::Run => match self.transport.mode() {
                    TapeMode::Play => "play",
                    TapeMode::Cue => "cue",
                    TapeMode::Review => "review",
                    TapeMode::Still | TapeMode::Stop => "still",
                },
            },
            carriage: match self.phase {
                Phase::Empty | Phase::Out => 0.0,
                Phase::Inserting(n) => 1.0 - n as f32 / fields(Shot::Insert) as f32,
                Phase::Ejecting(n) => n as f32 / fields(Shot::Eject) as f32,
                _ => 1.0,
            },
            thread: self.threaded(),
            speed: if self.phase == Phase::Run { self.transport.velocity() as f32 } else { self.wind as f32 },
            drum: self.drum(),
            wound: if self.tape.is_some() { (pos / end).clamp(0.0, 1.0) as f32 } else { 0.0 },
            seconds: (end / FIELD_RATE) as f32,
            counter: self.counter(),
            remain: if self.tape.is_some() { ((end - pos) / FIELD_RATE) as i32 } else { 0 },
            display: self.display,
            tracking: self.manual,
            searching: self.phase == Phase::Run && self.tracking.searching(),
            ep: self.ep(),
            hifi: self.phase == Phase::Run && self.transport.locked() && self.unrecorded == 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> Deck {
        // 保存先を触らないように、覚え書きは書き出さない (save を呼ばない)
        Deck::new(Arc::new(Mutex::new(Library::open())))
    }

    fn until(d: &mut Deck, mode: &str, limit: usize) -> usize {
        for i in 0..limit {
            if d.status().mode == mode {
                return i;
            }
            d.step();
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        panic!("{mode} にならない: {}", d.status().mode);
    }

    #[test]
    fn a_protected_tape_plays_by_itself_and_comes_back_out() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "insert", 2000);
        assert!(d.power, "カセットを入れると電源が入る");
        until(&mut d, "thread", 200);
        until(&mut d, "play", 200);
        (0..120).for_each(|_| d.step());
        let s = d.status();
        assert!(s.hifi && s.counter >= 1 && s.thread == 1.0, "{s:?}");
        d.press(Button::Eject);
        until(&mut d, "unthread", 2);
        until(&mut d, "eject", 200);
        until(&mut d, "out", 200);
        d.take();
        assert_eq!((d.status().mode, d.status().tape), ("empty", None));
    }

    #[test]
    fn a_dropped_tape_replaces_the_one_playing() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        d.insert("demo-cg");
        assert!(d.loader.is_none(), "手で入れるときは、先に取り出す");
        d.swap("ない");
        while d.message.is_none() {
            d.step();
        }
        assert_eq!((d.status().mode, d.status().tape.as_deref()), ("play", Some("demo-bars")), "読めなければ、前のテープのまま");
        d.swap("demo-cg");
        until(&mut d, "insert", 4000);
        assert_eq!(d.status().tape.as_deref(), Some("demo-cg"));
        until(&mut d, "play", 4000);
    }

    /// 絵の違いそのものは `rarvs-ntsc` のテストで確かめてある
    #[test]
    fn the_connection_survives_a_new_tape() {
        let mut d = deck();
        d.connect(Connection::SVideo);
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        assert_eq!(d.pipeline.params().output.connection, Connection::SVideo);
        let mut brightest = |wired: bool| {
            // 前のフィールドの絵が残らなくなるまで進めてから測る
            (0..4).for_each(|_| {
                d.align();
                d.step();
                d.picture(wired);
            });
            d.pipeline.output().data.chunks_exact(4).map(|p| p[0]).max().unwrap()
        };
        let (wired, cut) = (brightest(true), brightest(false));
        assert!(wired > 150 && cut < 60, "つないだとき {wired}、抜いたとき {cut}");
    }

    #[test]
    fn a_blank_tape_waits_and_shows_blue() {
        let mut d = deck();
        d.insert("demo-blank");
        until(&mut d, "stop", 2000);
        d.press(Button::Play);
        until(&mut d, "play", 300);
        assert!(matches!(d.output(), Output::Tape), "はじめは砂嵐");
        (0..120).for_each(|_| d.step());
        assert!(matches!(d.output(), Output::Color(BLUE)));
    }

    #[test]
    fn winding_stops_at_both_ends() {
        let mut d = deck();
        d.insert("demo-blank");
        until(&mut d, "stop", 2000);
        d.press(Button::Rew);
        until(&mut d, "stop", 60);
        d.press(Button::Ff);
        assert_eq!(d.status().mode, "ff");
        until(&mut d, "stop", 6000);
        assert!(d.status().wound > 0.999, "{}", d.status().wound);
        d.press(Button::Rew);
        until(&mut d, "stop", 6000);
        assert_eq!(d.status().wound, 0.0);
    }

    #[test]
    fn the_end_of_the_tape_rewinds() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        d.transport.seek(d.tape.as_ref().unwrap().reel.end() - 30.0);
        until(&mut d, "rew", 400);
        until(&mut d, "stop", 6000);
        assert_eq!(d.status().wound, 0.0);
    }

    #[test]
    fn buttons_do_nothing_without_power() {
        let mut d = deck();
        for b in [Button::Play, Button::Ff, Button::Eject, Button::Pause] {
            d.press(b);
            d.step();
            assert_eq!((d.status().mode, d.power), ("empty", false));
        }
    }

    /// 1 フィールドの処理が実時間に収まるか:
    /// `cargo test -p revhs --release field_time -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn field_time() {
        for tape in ["bars", "fireworks", "highway", "sunset", "cg", "weather", "aquarium"] {
            let mut d = deck();
            d.insert(&format!("demo-{tape}"));
            until(&mut d, "play", 4000);
            for mode in [Button::Play, Button::Ff] {
                d.press(mode);
                let mut times: Vec<_> = (0..180)
                    .map(|_| {
                        let t = std::time::Instant::now();
                        d.align();
                        d.step();
                        d.picture(true);
                        let mut a = [0.0; 1602];
                        d.tape_audio(&mut a);
                        d.mechanism_audio(&mut a[..801]);
                        t.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                times.sort_by(f64::total_cmp);
                eprintln!("{tape:>10} {mode:?}: 中央 {:.1} ms, 95% {:.1} ms", times[90], times[171]);
            }
        }
    }
}
