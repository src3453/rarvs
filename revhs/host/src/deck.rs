//! ビデオデッキ。ボタンと機構の状態を 1 フィールドずつ進める。
//!
//! 走行・ヘッドの軌跡・トラッキングは `rarvs-tape` のモデルがそのまま動く。ここにあるのは、その外側の
//! カセットの出し入れ、テープの装填、早巻き、カウンタ、画面表示、裏の入力端子に来た映像の録画。

use crate::library::{Format, Library, Loaded, fade, now, slot_seconds, this_year};
use crate::media::{FIELD_RATE, HEIGHT, Reel, WIDTH, sample_at};
use crate::osd::{Action, Item, Key, Menu, Settings, Values, format_name, heading, speed_name, tracking_bar};
use crate::stream::{Look, Stream};
use crate::tv::{TvSettings, separate};
use crate::words::{caption, kanji, say};
use crate::record::{GOP, Recorder, Saved};
use crate::sound::MechanismSound;
use rarvs_decksound::assets::Shot;
use rarvs_decksound::layers::Motion;
use rarvs_fx::audio::AudioProcessor;
use rarvs_ntsc::params::{AudioMode, Connection, LumaModel, MagneticModel, Params, YcSeparation};
use rarvs_ntsc::{Pipeline, RgbFrame, RgbaFrame};
use rarvs_tape::deck::{Deck as Transport, TapeMode, TapeScan, TapeSpeed};
use rarvs_tape::tracking::{Tracking, rf_profile};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, mpsc};

/// 早巻きの速さの上限 [倍] と、そこまで上がる時間、端の手前でそこから緩める時間 [秒]
const WIND_SPEED: f64 = 110.0;
const WIND_UP_S: f64 = 3.0;
const WIND_DOWN_S: f64 = 3.0;
/// 再生中のサーチが 9 倍まで上がる時間 [ms] (スチルで止まるときの減速も同じ強さ)
const SEARCH_RAMP_MS: f32 = 1000.0;
/// 録画されていないテープと分かってから、青い画面に切り替えるまで [フィールド]
const MUTE_AFTER: u32 = 55;
/// スチルのまま放っておくと、テープを守るために止まる [フィールド]
const STILL_LIMIT: u32 = 60 * 60 * 5;
/// 画面表示を出しておく長さ [フィールド]
const OSD_FIELDS: u32 = 240;
/// メニューで書き換えられる録画の年の下限 (VHS が発売された年) と、傷みの刻み
const FIRST_YEAR: i32 = 1976;
const WEAR_STEP: f32 = 5.0;
/// スチルは同じ所をこするので、再生よりこれだけ早く傷む [倍]
const STILL_WEAR: f64 = 5.5;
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
    Rec,
    Ff,
    Rew,
    Eject,
    TrackUp,
    TrackDown,
    Reset,
    Display,
    /// ビデオスイッチ
    Source,
    Up,
    Down,
    Left,
    Right,
    Back,
    Enter,
}

impl Button {
    /// メニューを動かすボタンなら、その向き
    pub fn key(self) -> Option<Key> {
        Some(match self {
            Button::Up => Key::Up,
            Button::Down => Key::Down,
            Button::Left => Key::Left,
            Button::Right => Key::Right,
            Button::Back => Key::Back,
            Button::Enter => Key::Enter,
            _ => return None,
        })
    }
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

// 何か所かで出す、画面の文字。字の選び方は [`crate::osd`] と同じ

fn stopped() -> &'static str {
    caption("ﾃｲｼ ■", "停止", "STOP ■")
}

fn forward() -> &'static str {
    caption("ﾊﾔｵｸﾘ ▶▶", "早送り", "FF ▶▶")
}

fn rewind() -> &'static str {
    caption("ﾏｷﾓﾄﾞｼ ◀◀", "巻戻し", "REW ◀◀")
}

fn no_tape() -> &'static str {
    caption("ﾃｰﾌﾟｶﾞｱﾘﾏｾﾝ", "テープがありません", "NO TAPE")
}

fn no_signal() -> &'static str {
    caption("ｼﾝｺﾞｳｶﾞｱﾘﾏｾﾝ", "信号がありません", "NO SIGNAL")
}

/// ビデオスイッチで選んだ、テレビに出す映像
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// デッキの映像。止まっているあいだは青い画面で、録画中は録っている映像
    Deck,
    /// 裏の入力端子に来ている映像。テープが回っていても、こちらを出す
    Line,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Deck => caption("ﾃﾞｯｷ", "デッキ", "DECK"),
            Source::Line => caption("ﾗｲﾝﾆｭｳﾘｮｸ", "ライン入力", "LINE IN"),
        }
    }
}

/// デッキの映像出力
#[derive(Debug, PartialEq)]
pub enum Output {
    /// 信号なし (電源が入っていない)
    Dead,
    /// デッキが作る一色の画面
    Color([u8; 3]),
    /// 裏の入力端子に来ている映像
    Line,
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
    /// 録画の速さ (`speed` はいまの送りの速さ)
    pub tape_speed: TapeSpeed,
    /// 入っているカセットの種類
    pub tape_format: Format,
    pub hifi: bool,
    /// 録画しているか、録画を始めるところ
    pub recording: bool,
    /// 設定のメニューを開いている
    pub menu: bool,
    /// ビデオスイッチで選んでいる映像
    pub source: Source,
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
    /// まだ `wear` に足していない傷み。1 フィールドぶんは小さすぎて、f32 に足すと丸めで消える
    rub: f64,
    /// 録画した年と、書き換える前の年
    year: i32,
    original_year: i32,
    seed: i32,
    protected: bool,
    /// 録画の速さと、書き換える前の速さ
    speed: TapeSpeed,
    original_speed: TapeSpeed,
    format: Format,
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
    settings: Settings,
    /// テープの信号を軽い近似で計算する
    light: bool,
    /// つないであるテレビの Y/C 分離
    separation: YcSeparation,
    menu: Option<Menu>,
    /// メニューで書き換えたか、録画したテープ。棚とラベルの表示に反映する
    pub edited: Option<String>,
    /// 棚に置く、録画できるテープの本数が変わった
    pub restocked: bool,
    source: Source,
    /// 裏の入力端子に来ている映像と音声
    line: Option<Arc<RgbFrame>>,
    line_sound: Vec<f32>,
    /// 入力をそのままテレビへ通す、テープの劣化のない経路
    through: Pipeline,
    /// 配信モードで入力に劣化を付けるときの、音の経路
    line_audio: Option<AudioProcessor>,
    stream: Stream,
    /// 頭まで戻して、読めるのを待っている (繰り返し再生)
    looping: bool,
    /// テープを巻き終えたら録画を始める
    armed: bool,
    take: Option<Recorder>,
    /// 録り終えて、動画にまとめているテープ
    saving: Vec<(String, mpsc::Receiver<Saved>)>,
}

fn fields(shot: Shot) -> u32 {
    (shot.seconds() as f64 * FIELD_RATE) as u32
}

/// 再生 1 フィールドで増える傷み。`life` 分で 0 から 100 になる
fn wear_per_field(life: u32) -> f64 {
    100.0 / (life.max(1) as f64 * 60.0 * FIELD_RATE)
}

fn clock(seconds: i32) -> String {
    let s = seconds.unsigned_abs();
    if kanji() {
        return format!("{}{}:{:02}:{:02}", if seconds < 0 { "-" } else { "" }, s / 3600, s / 60 % 60, s % 60);
    }
    format!("{}{:02}h{:02}m{:02}s", if seconds < 0 { "-" } else { " " }, s / 3600, s / 60 % 60, s % 60)
}

/// テープの状態から、録画・再生の経路の設定を作る
fn tape_params(wear: f32, fade: f32, format: Format, speed: TapeSpeed, seed: i32) -> Params {
    look_params(&Look { wear: wear * 0.8, noise: 4.0 + wear * 0.4, shake: 5.0 + wear * 0.32, fade, tracking: 0.0, format, speed }, seed)
}

/// 劣化の度合いから、録画・再生の経路の設定を作る
fn look_params(look: &Look, seed: i32) -> Params {
    let Look { format, speed, .. } = *look;
    // 遅いほど揺れが増えて輪郭がぼける。細いトラックで増える雑音は、テープの処理が速度から計算する
    // 細いトラックは小さい傷でも欠けるので、1 個の欠落は短く、数は多い (欠ける量は同じ)
    let (shake, luma, dropout) = match speed {
        TapeSpeed::Sp => (0.0, 1.0, 1.0),
        TapeSpeed::Lp => (4.0, 0.92, 0.6),
        TapeSpeed::Ep => (8.0, 0.85, 0.4),
    };
    let knobs = rarvs_ffi::knobs::Knobs {
        format_index: match format {
            Format::Vhs => 0,
            Format::Svhs => 1,
        },
        wear: look.wear as f64,
        noise: look.noise as f64,
        shake: (look.shake + shake) as f64,
        fade: look.fade as f64,
        seed,
        ..Default::default()
    };
    let mut p = rarvs_ffi::knobs::build(&knobs).expect("上書きのない設定");
    p.deck.tracking_shift = 0.75;
    p.deck.auto_tracking_s = 3.0;
    p.deck.accel_ms = SEARCH_RAMP_MS;
    p.deck.tape_speed = speed;
    p.tape.luma_bw_mhz *= luma;
    p.tape.dropout_length *= dropout;
    p.tape.dropout_rate /= dropout;
    p.audio.mode = AudioMode::Hifi;
    p.audio.hiss_db = -50.0;
    p
}

/// 画質を落として軽くする。輝度の FM の変調と復調をやめて帯域と雑音だけの近似にし、磁気の飽和も省く。
/// 雑音、ドロップアウト、トラッキングのずれ、早送りのノイズバーは近似でも出る
fn lighten(p: &mut Params) {
    p.tape.luma_model = LumaModel::Simple;
    p.tape.magnetic_model = MagneticModel::Linear;
}

impl Deck {
    pub fn new(library: Arc<Mutex<Library>>) -> Self {
        let settings = library.lock().unwrap().settings();
        let mut deck = Self {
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
            pipeline: Pipeline::new(tape_params(0.0, 0.0, Format::Vhs, TapeSpeed::Sp, 0)),
            audio: None,
            cursor: 0,
            sound: MechanismSound::new(),
            frame: RgbFrame::new(WIDTH, HEIGHT),
            scan: TapeScan::default(),
            message: None,
            settings,
            light: false,
            separation: TvSettings::default().separation(),
            menu: None,
            edited: None,
            restocked: false,
            source: Source::Deck,
            line: None,
            line_sound: Vec::new(),
            through: Pipeline::new(Params::default()),
            line_audio: None,
            stream: Stream::default(),
            looping: false,
            armed: false,
            take: None,
            saving: Vec::new(),
        };
        deck.retune();
        deck
    }

    /// 入っているテープと画質の設定から、信号の経路を作り直す。つなぎ方は変えない
    fn retune(&mut self) {
        let look = self.look();
        let mut p = match &self.tape {
            t if self.stream.on => look_params(&look.unwrap_or_default(), t.as_ref().map_or(0, |t| t.seed)),
            Some(t) => tape_params(t.wear, fade(t.year), t.format, t.speed, t.seed),
            None => tape_params(0.0, 0.0, Format::Vhs, TapeSpeed::Sp, 0),
        };
        self.settings.apply(&mut p);
        if self.light {
            lighten(&mut p);
        }
        let connection = self.pipeline.params().output.connection;
        p.output.connection = connection;
        separate(self.separation, &mut p);
        if self.stream.on && look.is_none() {
            p.tape.enabled = false;
        }
        self.pipeline.set_params(p);
        const SEED: i32 = 4409;
        let mut p = match &look {
            // 配信モードでは、入力の映像もテープに録ったように見せられる
            Some(l) => look_params(l, SEED),
            // テープも電波も通らない、線 1 本ぶんの信号
            None => Params { seed: SEED as u64, ..Params::default() },
        };
        self.settings.apply(&mut p);
        p.rf.enabled = false;
        match &look {
            Some(l) => {
                if self.light {
                    lighten(&mut p);
                }
                self.through.set_tracking(rf_profile(&p.deck, l.tracking / 100.0, self.through.standard().raster_lines));
                self.line_audio = Some(AudioProcessor::new(&p.audio, &p.audio_env(), 48_000));
            }
            None => {
                p.tape.enabled = false;
                self.through.set_tracking(Vec::new());
                self.line_audio = None;
            }
        }
        p.output.connection = connection;
        separate(self.separation, &mut p);
        self.through.set_params(p);
    }

    /// 配信モードで付ける劣化。切ってあるか、配信モードでなければ None
    fn look(&self) -> Option<Look> {
        (self.stream.on && self.stream.effect).then_some(self.stream.look)
    }

    /// 配信モードの設定を変える
    pub fn set_stream(&mut self, to: Stream) {
        let before = (self.stream.on, self.look());
        if to.on && !self.stream.on {
            self.menu = None;
        }
        self.stream = to;
        if before == (to.on, self.look()) {
            return;
        }
        self.retune();
        if self.audio.is_some() {
            self.open_audio();
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// 画質の設定をまとめて変える
    pub fn adjust(&mut self, to: Settings) {
        let before = self.settings;
        self.settings.adopt(to);
        if self.settings != before {
            self.library.lock().unwrap().set_settings(self.settings);
            self.retune();
        }
    }

    /// 電源を入れて、テレビに出す映像を選ぶ
    pub fn select(&mut self, source: Source) {
        self.power = true;
        self.source = source;
    }

    /// 軽い近似との切り替え。テープは止めない
    pub fn set_light(&mut self, light: bool) {
        if self.light != light {
            self.light = light;
            self.retune();
        }
    }

    /// テレビを取り替えたか、テレビの Y/C 分離を切り替えた
    pub fn face(&mut self, tv: TvSettings) {
        let separation = tv.separation();
        if self.separation != separation {
            self.separation = separation;
            self.retune();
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
        if self.recording() && self.tape.as_ref().is_some_and(|t| t.id == id) {
            return;
        }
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
            Err(_) => Err(say("テープを読めません", "Cannot read the tape").to_owned()),
            Ok(r) => r,
        };
        self.loader = None;
        match loaded {
            Err(e) => self.message = Some(e),
            Ok(mut l) => {
                self.cut();
                self.remember();
                // 同じテープの入れ直しなら、読んでいるあいだに進んだぶんも引き継ぐ
                if let Some(t) = self.tape.as_ref().filter(|t| t.id == l.id) {
                    (l.memory.pos, l.memory.wear, l.memory.format, l.year, l.speed) = (self.transport.position(), t.wear, t.format, t.year, t.speed);
                }
                (self.wind, self.osd) = (0.0, None);
                let pos = l.memory.pos.clamp(0.0, l.reel.end() - 2.0);
                self.transport = Transport::new(pos, false);
                self.transport.set_mode(TapeMode::Stop);
                self.tape = Some(Tape {
                    id: l.id,
                    reel: l.reel,
                    wear: l.memory.wear,
                    rub: 0.0,
                    year: l.year,
                    original_year: l.original_year,
                    seed: l.seed,
                    protected: l.protected,
                    speed: l.speed,
                    original_speed: l.original_speed,
                    format: l.memory.format,
                    counter_zero: pos,
                });
                self.retune();
                (self.audio, self.looping) = (None, false);
                if self.stream.on {
                    // 配信モードでは機構の動きを見せないので、読めしだい再生する
                    self.power = true;
                    self.phase = Phase::Stop;
                    self.play();
                    self.phase = Phase::Threading(0, TapeMode::Play);
                } else {
                    self.pull_in();
                }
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
            self.menu = None;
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
        if self.recording() && matches!(b, Button::Play | Button::Pause | Button::Rec | Button::Ff | Button::Rew) {
            // 録画中は、一時停止と再開だけを受ける
            if let Some(take) = &mut self.take
                && (b == Button::Pause || (take.paused && matches!(b, Button::Play | Button::Rec)))
            {
                take.paused = !take.paused;
                let text = self.rec_text();
                self.sound.clunk();
                self.show(Some(text));
            }
            return;
        }
        match b {
            Button::Rec => self.record(),
            Button::Play if self.phase == Phase::Out => self.pull_in(),
            Button::Play => self.play(),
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
                    self.show(Some(stopped()));
                }
                _ => {}
            },
            Button::TrackUp | Button::TrackDown => {
                let step = if b == Button::TrackUp { 0.05 } else { -0.05 };
                self.manual = (self.manual + step).clamp(-1.0, 1.0);
                self.osd = Some((format!("{}\n{}", caption("ﾄﾗｯｷﾝｸﾞ", "トラッキング", "TRACKING"), tracking_bar(self.manual)), OSD_FIELDS));
            }
            Button::Reset => {
                let pos = self.transport.position();
                if let Some(t) = &mut self.tape {
                    t.counter_zero = pos;
                }
            }
            Button::Display => self.display = (self.display + 1) % 3,
            Button::Source => {
                self.source = if self.source == Source::Deck { Source::Line } else { Source::Deck };
                self.sound.clunk();
                // 選んだ映像の名前は、ほかの文字と一緒に出る
                let text = if self.recording() { self.rec_text() } else { "" };
                self.show(Some(text));
            }
            _ => {
                if let Some(key) = b.key() {
                    self.navigate(key);
                }
            }
        }
    }

    // ---- 録画 ----

    /// 裏の入力端子に来ているもの。`step` の前に、毎フィールド渡す
    pub fn feed(&mut self, frame: Option<Arc<RgbFrame>>, sound: &[f32]) {
        self.line = frame;
        self.line_sound.clear();
        self.line_sound.extend(sound);
    }

    fn rec_text(&self) -> &'static str {
        if self.take.as_ref().is_some_and(|t| t.paused) { caption("ﾛｸｶﾞ ｲﾁｼﾞﾃｲｼ", "録画 一時停止", "REC PAUSE") } else { caption("ﾛｸｶﾞ ●", "録画", "REC ●") }
    }

    fn recording(&self) -> bool {
        self.armed || self.take.is_some()
    }

    /// 録画ボタン。つめの残ったテープが止まっていて、入力に映像が来ているときだけ効く
    fn record(&mut self) {
        let refusal = match (&self.tape, self.phase) {
            (Some(t), Phase::Stop) if self.saving(&t.id) => caption("ｵﾏﾁｸﾀﾞｻｲ", "お待ちください", "PLEASE WAIT"),
            (Some(t), Phase::Stop) if t.protected => caption("ﾛｸｶﾞﾃﾞｷﾏｾﾝ", "録画できません", "CANNOT REC"),
            (Some(_), Phase::Stop) if self.line.is_none() => no_signal(),
            (Some(_), Phase::Stop) => {
                self.go(TapeMode::Play);
                self.armed = true;
                return self.show(Some(self.rec_text()));
            }
            (None, Phase::Empty) => no_tape(),
            _ => return,
        };
        self.show(Some(refusal));
    }

    fn saving(&self, id: &str) -> bool {
        self.saving.iter().any(|s| s.0 == id)
    }

    /// テープを巻き終えて、録り始める
    fn start_take(&mut self) {
        self.armed = false;
        let Some(t) = &mut self.tape else { return };
        // 前の録画の途中からなら区切りまで、何も録っていない所からなら前の録画の終わりまで、戻してからつなぐ
        let pos = self.transport.position();
        let start = (pos as i64).min(t.reel.recorded_end()) / GOP * GOP;
        t.counter_zero += start as f64 - pos;
        // 動画を置き換えられるように、読むのをやめる
        t.reel.erase();
        self.transport = Transport::new(start as f64, false);
        (self.unrecorded, self.still, self.audio) = (0, 0, None);
        self.take = Some(Recorder::start(&self.library, &t.id, start));
    }

    /// 録画の 1 フィールド
    fn run_take(&mut self, end: f64) {
        let Some(take) = &mut self.take else { return };
        let pos = self.transport.position();
        if take.broken() {
            return self.unthread(After::Stop);
        }
        if pos >= end - 4.0 {
            return self.unthread(After::Rewind);
        }
        if take.paused {
            self.still += 1;
            if self.still > STILL_LIMIT {
                self.unthread(After::Stop);
            }
            return;
        }
        self.still = 0;
        take.push(self.line.clone(), &self.line_sound);
        self.transport.seek(pos + 1.0);
        self.rub(1.0);
    }

    /// 録画をここまでにして、動画にまとめ始める
    fn cut(&mut self) {
        self.armed = false;
        if let (Some(take), Some(t)) = (self.take.take(), &self.tape) {
            self.saving.push((t.id.clone(), take.finish()));
        }
    }

    /// 録画していれば止める。画面を閉じるときに使う
    pub fn halt(&mut self) {
        if self.recording() {
            self.unthread(After::Stop);
        }
    }

    /// まとめ終わった録画を、デッキの中のテープに反映する
    fn collect(&mut self) {
        let Some((i, saved)) = self.saving.iter().enumerate().find_map(|(i, s)| match s.1.try_recv() {
            Err(mpsc::TryRecvError::Empty) => None,
            Ok(saved) => Some((i, Some(saved))),
            Err(_) => Some((i, None)),
        }) else {
            return;
        };
        let (id, _) = self.saving.remove(i);
        if let Some((loaded, trouble)) = saved {
            if let Some(why) = trouble {
                self.message = Some(format!("{}\n{why}", say("録画を保存できませんでした。", "The recording could not be saved.")));
            }
            if let (Some(t), Ok(l)) = (self.tape.as_mut().filter(|t| t.id == id), loaded) {
                (t.reel, t.year, t.original_year, t.protected) = (l.reel, l.year, l.original_year, l.protected);
                self.retune();
            }
        }
        self.edited = Some(id);
    }

    /// テープではなく、入力の映像を出しているか。録画中は、どちらを選んでいても録っている映像になる
    fn monitoring(&self) -> bool {
        self.source == Source::Line || self.recording()
    }

    // ---- 設定のメニュー ----

    fn navigate(&mut self, key: Key) {
        let Some(menu) = &mut self.menu else {
            if key == Key::Enter {
                (self.menu, self.osd) = (Some(Menu::open()), None);
            }
            return;
        };
        match menu.press(key) {
            Action::Stay => {}
            Action::Close => self.menu = None,
            Action::Change(item, dir) => self.change(item, dir),
        }
    }

    /// 項目の値を動かす。`dir` の 0 は決定ボタン
    fn change(&mut self, item: Item, dir: i32) {
        match item {
            Item::Tracking => self.manual = if dir == 0 { 0.0 } else { (self.manual + dir as f32 * 0.05).clamp(-1.0, 1.0) },
            Item::Wear | Item::Year | Item::Format | Item::Speed => self.rewrite(item, dir),
            Item::AutoPlay => {
                self.settings.auto_play = !self.settings.auto_play;
                self.library.lock().unwrap().set_settings(self.settings);
            }
            _ => {
                let before = self.settings;
                if item == Item::AutoTracking {
                    self.settings.auto_tracking = !before.auto_tracking;
                } else {
                    self.settings.change(item, dir);
                }
                if self.settings == before {
                    return;
                }
                self.restocked |= self.settings.blanks != before.blanks;
                self.library.lock().unwrap().set_settings(self.settings);
                self.retune();
                if item == Item::AutoTracking && self.settings.auto_tracking {
                    // 手で合わせたぶんを捨てて、探し直す
                    self.manual = 0.0;
                    let p = self.pipeline.params();
                    self.tracking.disturb(&p.deck, p.seed);
                }
            }
        }
    }

    /// 入っているテープの傷みか、録画した年か、種類か、録画の速さを書き換える
    fn rewrite(&mut self, item: Item, dir: i32) {
        // 録っている途中で、テープの長さや傷みは変えられない
        if self.recording() {
            return;
        }
        let Some(t) = self.tape.as_mut().filter(|_| dir != 0 || matches!(item, Item::Format | Item::Speed)) else { return };
        if item == Item::Wear {
            // 半端な値からは、まず隣の刻みに合わせる
            let at = t.wear.round() / WEAR_STEP;
            let next = if dir > 0 { at.floor() + 1.0 } else { at.ceil() - 1.0 };
            t.wear = (next * WEAR_STEP).clamp(0.0, 100.0);
        } else if item == Item::Format {
            t.format = match t.format {
                Format::Vhs => Format::Svhs,
                Format::Svhs => Format::Vhs,
            };
            self.library.lock().unwrap().update(&t.id, |m| m.format = t.format);
        } else if item == Item::Speed {
            // 端まで行ったら、反対の端に回る。決定ボタンは右と同じ
            t.speed = match (t.speed, dir < 0) {
                (TapeSpeed::Sp, false) | (TapeSpeed::Ep, true) => TapeSpeed::Lp,
                (TapeSpeed::Lp, false) | (TapeSpeed::Sp, true) => TapeSpeed::Ep,
                (TapeSpeed::Ep, false) | (TapeSpeed::Lp, true) => TapeSpeed::Sp,
            };
            let speed = (t.speed != t.original_speed).then_some(t.speed);
            let mut l = self.library.lock().unwrap();
            l.update(&t.id, |m| m.speed = speed);
            if l.slot_path(&t.id).is_some() {
                // 同じカセットに、遅いほど長く入る
                t.reel.stretch(slot_seconds(t.speed));
                if self.transport.position() > t.reel.end() - 2.0 {
                    self.transport.seek(t.reel.end() - 2.0);
                }
            }
        } else {
            t.year = (t.year + dir).clamp(FIRST_YEAR, this_year());
            let year = (t.year != t.original_year).then_some(t.year);
            self.library.lock().unwrap().update(&t.id, |m| m.year = year);
        }
        self.edited = Some(t.id.clone());
        self.remember();
        self.retune();
        // 音の途切れ方も、傷みと録画の速さで決まる
        if item != Item::Year && self.audio.is_some() {
            self.open_audio();
        }
    }

    fn show(&mut self, text: Option<&str>) {
        self.osd = text.map(|t| (t.to_owned(), OSD_FIELDS));
    }

    /// 再生する。本物のデッキのように、映像もテープに切り替わる
    fn play(&mut self) {
        self.source = Source::Deck;
        self.go(TapeMode::Play);
    }

    fn go(&mut self, mode: TapeMode) {
        self.show(Some(match mode {
            TapeMode::Play => caption("ｻｲｾｲ ▶", "再生", "PLAY ▶"),
            TapeMode::Cue => forward(),
            TapeMode::Review => rewind(),
            TapeMode::Still => caption("ｲﾁｼﾞﾃｲｼ", "静止", "PAUSE"),
            TapeMode::Stop => stopped(),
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
        self.open_audio();
    }

    fn open_audio(&mut self) {
        let p = self.pipeline.params();
        let mut env = p.audio_env();
        if let Some(v) = &mut env.video {
            v.start_field = self.pipeline.field_index();
        }
        self.audio = Some(AudioProcessor::new(&p.audio, &env, 48_000));
    }

    fn unthread(&mut self, after: After) {
        self.cut();
        // 引き出している途中なら、引き出したぶんだけ戻す
        let total = fields(Shot::Unload);
        let left = (total as f32 * self.threaded()).ceil() as u32;
        self.sound.play(Shot::Unload);
        self.transport.set_mode(TapeMode::Stop);
        self.phase = Phase::Unthreading(left.max(1), after);
        self.remember();
        match after {
            After::Rewind => self.show(Some(rewind())),
            _ => self.show(Some(stopped())),
        }
    }

    fn wind(&mut self, dir: i8) {
        self.show(Some(if dir > 0 { forward() } else { rewind() }));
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
        self.collect();
        let end = self.tape.as_ref().map_or(0.0, |t| t.reel.end());
        self.phase = match self.phase {
            Phase::Inserting(0) => {
                if self.tape.as_ref().is_some_and(|t| t.protected) && self.settings.auto_play {
                    // つめの折れたテープは、入れるとそのまま再生が始まる (メニューで切れる)
                    self.phase = Phase::Stop;
                    self.play();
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
                if self.tape.as_ref().is_some_and(|t| t.reel.ready(pos) && !self.saving(&t.id)) {
                    if self.armed {
                        self.start_take();
                    } else {
                        self.start(mode);
                    }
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
            if self.take.is_some() {
                self.run_take(end);
            } else {
                self.run(end);
            }
        }
        if let Some((_, left)) = &mut self.osd {
            *left -= 1;
            if *left == 0 {
                self.osd = None;
            }
        }
        if self.menu.as_mut().is_some_and(|m| !m.step()) {
            self.menu = None;
        }
        if self.fields.is_multiple_of(600) {
            self.remember();
        }
    }

    fn step_wind(&mut self, end: f64) {
        let target = if let Phase::Wind(d) = self.phase { d as f64 * WIND_SPEED } else { 0.0 };
        let pos = self.transport.position();
        let (up, down) = (WIND_SPEED / (WIND_UP_S * FIELD_RATE), WIND_SPEED / (WIND_DOWN_S * FIELD_RATE));
        if target != 0.0 {
            // 端の手前では、当たらないように緩める
            let room = if target > 0.0 { end - pos } else { pos };
            let limit = (2.0 * down * room.max(0.0)).sqrt().max(2.0);
            let want = target.signum() * target.abs().min(limit);
            // 減速は、緩める曲線から遅れないように少し強くかける
            let faster = self.wind * want >= 0.0 && want.abs() > self.wind.abs();
            let step = if faster { up } else { down * 1.5 };
            self.wind += (want - self.wind).clamp(-step, step);
            let next = (pos + self.wind).clamp(0.0, end);
            self.transport.seek(next);
            if (next <= 0.0 && target < 0.0) || (next >= end && target > 0.0) {
                self.sound.clunk();
                self.phase = Phase::Stop;
                self.show(Some(stopped()));
                self.remember();
            }
        } else {
            self.wind = 0.0;
        }
    }

    fn run(&mut self, end: f64) {
        let mode = self.transport.mode();
        let pos = self.transport.position();
        if self.looping {
            // 頭の映像が読めるまで、終わりの絵のまま待つ
            if !self.tape.as_ref().is_some_and(|t| t.reel.ready(pos)) {
                return;
            }
            self.looping = false;
        }
        // 録画用テープは、録ってある所の終わりで繰り返す
        let last = self.tape.as_ref().map_or(end, |t| (t.reel.recorded_end() as f64).min(end));
        if self.stream.on && self.stream.repeat && last > 60.0 && pos >= last - 4.0 && matches!(mode, TapeMode::Play | TapeMode::Cue) {
            self.transport.set_mode(TapeMode::Play);
            self.transport.seek(0.0);
            self.looping = true;
            return;
        }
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
        // 配信モードでは、設定したずれのまま保つ
        let offset = if self.stream.on { self.look().map_or(0.0, |l| l.tracking / 100.0) } else { self.tracking.offset() };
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
        self.rub(if mode == TapeMode::Still { STILL_WEAR } else { 1.0 });
    }

    /// ドラムに巻かれているあいだ、テープは少しずつ傷む
    fn rub(&mut self, times: f64) {
        let Some(t) = &mut self.tape else { return };
        t.rub += wear_per_field(self.settings.tape_life) * times;
        if t.rub >= 0.001 {
            t.wear = (t.wear + std::mem::take(&mut t.rub) as f32).min(100.0);
        }
    }

    /// この走査の映像出力
    pub fn output(&self) -> Output {
        if !self.power {
            return Output::Dead;
        }
        if self.monitoring() {
            return if self.line.is_some() { Output::Line } else { Output::Color(BLUE) };
        }
        let blank = self.unrecorded > MUTE_AFTER && self.transport.mode() == TapeMode::Play;
        if self.phase != Phase::Run || blank {
            return Output::Color(BLUE);
        }
        Output::Tape
    }

    /// テレビへの出し方 (コンポジット / S 映像) を変える
    pub fn connect(&mut self, connection: Connection) {
        let mut p = self.pipeline.params().clone();
        p.output.connection = connection;
        self.pipeline.set_params(p);
        let mut p = self.through.params().clone();
        p.output.connection = connection;
        self.through.set_params(p);
    }

    /// 映像を信号に通す。`wired` が偽なら線が抜けていて、受像機には何も届かない。絵と、そのフィールドの番号を返す
    pub fn picture(&mut self, wired: bool) -> (&RgbaFrame, u64) {
        let menu = self.menu().filter(|_| wired);
        let output = self.output();
        if output == Output::Line && wired && let Some(line) = &self.line {
            self.through.set_menu_kanji(kanji());
            self.through.set_menu(menu);
            let field = self.through.field_index();
            return (self.through.process_field(line), field);
        }
        self.pipeline.set_menu_kanji(kanji());
        self.pipeline.set_menu(menu);
        let field = self.pipeline.field_index();
        let color = match output {
            _ if !wired => Some([0; 3]),
            Output::Dead | Output::Line => Some([0; 3]),
            Output::Color(c) => Some(c),
            Output::Tape => None,
        };
        // 走査の偶奇を、出力するフィールドに合わせる
        if let Some(c) = color {
            self.pipeline.set_tape_scan(None);
            return (self.pipeline.process_standby(c), field);
        }
        if let Some(t) = &mut self.tape {
            t.reel.compose(&self.scan.lines, &mut self.frame);
        }
        self.pipeline.set_tape_scan(Some(self.scan.clone()));
        (self.pipeline.process_field(&self.frame), field)
    }

    /// 次の走査と信号の処理が、同じ偶奇のフィールドになるようにする。テレビに出していないあいだ、信号の処理は止まっている。
    /// 走査の偶奇はテープの位置と組なので、そちらを動かすとヘッドが隣のトラックに乗ってしまう
    pub fn align(&mut self) {
        if (self.fields + 1) & 1 != self.pipeline.field_index() & 1 {
            self.pipeline.skip_field();
        }
    }

    /// 映像に重ねる文字
    fn menu(&self) -> Option<String> {
        if !self.power {
            return None;
        }
        if let Some(m) = &self.menu {
            let tape = self.tape.as_ref().map(|t| (t.wear, t.year, t.format, t.speed));
            return Some(m.draw(&Values { settings: self.settings, tracking: self.manual, tape }));
        }
        if self.stream.on && !self.stream.osd {
            return None;
        }
        let shadow = |s: &str| format!("<edge=black>{s}</edge>");
        // 動作。漢字の並べ方は、RARVS の OSD のプリセット「据え置きデッキ (漢字)」に合わせてある
        let state = |s: &str| if kanji() { format!("<pos={},48><align=right>{}\n<align=left>", WIDTH - 64, shadow(&heading(s))) } else { format!("<pos=64,52>{}\n", shadow(s)) };
        let mut out = String::new();
        // 映像が出ているときは、上に重ねたままにしない
        let monitoring = self.monitoring();
        let standby = if monitoring { self.line.is_none() } else { self.phase != Phase::Run };
        if let Some((text, _)) = self.osd.as_ref().filter(|o| !o.0.is_empty()) {
            let bar = text.contains('\n');
            for (i, line) in text.lines().enumerate() {
                let red = self.recording() && line == self.rec_text();
                let line = if red { format!("<color=red>{line}</color>") } else { line.to_owned() };
                out += &if !kanji() {
                    format!("<pos=64,{}>{}\n", 52 + i * 34, shadow(&line))
                } else if bar {
                    // トラッキングの調整は、下の中央に出す
                    format!("<pos={},{}><align=center>{}\n<align=left>", WIDTH / 2, 334 + i * 32, shadow(&line))
                } else {
                    state(&line)
                };
            }
        } else if standby && monitoring {
            out += &state(no_signal());
        } else if standby && self.phase == Phase::Empty && self.loader.is_none() {
            out += &state(no_tape());
        }
        if standby || self.osd.is_some() {
            // 選んでいる映像の名前。右上に、右端をそろえて書く
            // 漢字では、右上に動作を書くので、左上に書く
            out += &if kanji() {
                format!("<pos=64,52>{}\n", shadow(self.source.name()))
            } else {
                format!("<pos={},52><align=right>{}\n<align=left>", WIDTH - 64, shadow(self.source.name()))
            };
        }
        if self.tape.is_some() && (standby || self.osd.is_some()) {
            // 本物の S-VHS デッキのように、S-VHS のときだけ種類を出す
            let format = if self.tape_format() == Format::Svhs { format!("{} ", format_name(Format::Svhs)) } else { String::new() };
            let (speed, count) = (speed_name(self.tape_speed()), clock(self.counter()));
            out += &if kanji() {
                format!("<pos=64,404>{}\n<pos={},404><align=right>{}\n<align=left>", shadow(&format!("{format}{speed}")), WIDTH - 64, shadow(&count))
            } else {
                format!("<pos=64,404>{}\n", shadow(&format!("{format}{speed}  {count}")))
            };
        }
        (!out.is_empty()).then_some(out)
    }

    /// テープか、通している入力の音声 (ステレオ) を 1 フィールドぶん作る
    pub fn tape_audio(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if self.monitoring() {
            out.iter_mut().zip(&self.line_sound).for_each(|(o, v)| *o = *v);
            if let Some(p) = &mut self.line_audio {
                p.process(out);
            }
            return;
        }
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
            velocity: self.velocity(),
            drum_hz: s.field_rate / 2.0,
            field_lines: s.total_lines_per_field as f32,
            track_shift: self.pipeline.params().deck.tape_speed.alignment(),
        };
        self.sound.render(&motion, (self.wind.abs() / WIND_SPEED) as f32, out);
    }

    /// ドラムに巻かれて走っているテープの速さ [倍]
    fn velocity(&self) -> f32 {
        match &self.take {
            Some(take) if take.paused => 0.0,
            Some(_) => 1.0,
            None if self.phase == Phase::Run => self.transport.velocity() as f32,
            None => 0.0,
        }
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

    fn tape_speed(&self) -> TapeSpeed {
        self.tape.as_ref().map_or(TapeSpeed::Sp, |t| t.speed)
    }

    fn tape_format(&self) -> Format {
        self.tape.as_ref().map_or(Format::Vhs, |t| t.format)
    }

    fn counter(&self) -> i32 {
        let zero = self.tape.as_ref().map_or(0.0, |t| t.counter_zero);
        ((self.transport.position() - zero) / FIELD_RATE) as i32
    }

    pub fn probe(&self) -> DeckProbe {
        let track = self.transport.position();
        let running = self.phase == Phase::Run && self.take.is_none();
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
                Phase::Run if self.take.as_ref().is_some_and(|t| t.paused) => "rec_pause",
                Phase::Run if self.take.is_some() => "rec",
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
            speed: if self.phase == Phase::Run { self.velocity() } else { self.wind as f32 },
            drum: self.drum(),
            wound: if self.tape.is_some() { (pos / end).clamp(0.0, 1.0) as f32 } else { 0.0 },
            seconds: (end / FIELD_RATE) as f32,
            counter: self.counter(),
            remain: if self.tape.is_some() { ((end - pos) / FIELD_RATE) as i32 } else { 0 },
            display: self.display,
            tracking: self.manual,
            searching: self.phase == Phase::Run && self.tracking.searching(),
            tape_speed: self.tape_speed(),
            tape_format: self.tape_format(),
            hifi: self.take.is_some() || (self.phase == Phase::Run && self.transport.locked() && self.unrecorded == 0),
            recording: self.recording(),
            menu: self.menu.is_some(),
            source: self.source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tv::TvKind;

    fn deck() -> Deck {
        // 手元の覚え書きは読まない。保存先もないので、save は呼ばない
        Deck::new(Arc::new(Mutex::new(Library::open_at(std::path::Path::new("覚え書きのない場所")))))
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
    fn auto_play_can_be_turned_off() {
        let mut d = deck();
        d.power = true;
        use Button::*;
        // DECK: AUTO PLAY
        [Enter, Down, Down, Enter, Enter].into_iter().for_each(|b| d.press(b));
        assert!(!d.library.lock().unwrap().settings().auto_play);
        d.insert("demo-bars");
        until(&mut d, "stop", 4000);
        (0..60).for_each(|_| d.step());
        assert_eq!(d.status().mode, "stop");
        d.press(Play);
        until(&mut d, "play", 4000);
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

    fn stream() -> Stream {
        Stream { on: true, ..Stream::default() }
    }

    #[test]
    fn streaming_replaces_the_damage_and_gives_it_back() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        let noise = |d: &Deck| (d.pipeline.params().tape.enabled, d.pipeline.params().tape.clone());
        let own = noise(&d).1;
        d.set_stream(stream());
        assert!(noise(&d).0 && d.through.params().tape.enabled, "入力の映像にも劣化が付く");
        assert_ne!(noise(&d).1, own);
        d.set_stream(Stream { effect: false, ..stream() });
        assert!(!noise(&d).0 && !d.through.params().tape.enabled);
        d.set_stream(Stream { on: false, ..stream() });
        assert_eq!(noise(&d), (true, own), "テープの傷みは書き換えない");
        assert!(!d.through.params().tape.enabled);
    }

    #[test]
    fn streaming_plays_at_once_and_repeats() {
        let mut d = deck();
        d.settings.auto_play = false;
        d.set_stream(stream());
        d.select(Source::Line);
        d.swap("demo-bars");
        until(&mut d, "play", 4000);
        assert_eq!(d.status().source, Source::Deck);
        let end = d.tape.as_ref().unwrap().reel.recorded_end() as f64;
        d.transport.seek(end - 10.0);
        (0..30).for_each(|_| d.step());
        assert_eq!(d.status().mode, "play");
        assert!(d.transport.position() < 30.0, "{}", d.transport.position());
        d.set_stream(Stream { repeat: false, ..stream() });
        d.transport.seek(d.tape.as_ref().unwrap().reel.end() - 10.0);
        until(&mut d, "unthread", 30);
    }

    #[test]
    fn streaming_can_hide_the_osd() {
        let mut d = deck();
        d.set_stream(stream());
        d.select(Source::Line);
        assert!(d.menu().is_some_and(|m| m.contains("NO SIGNAL")));
        d.set_stream(Stream { osd: false, ..stream() });
        assert_eq!(d.menu(), None);
    }

    /// 絵の違いそのものは `rarvs-ntsc` のテストで確かめてある
    #[test]
    fn the_connection_survives_a_new_tape() {
        let mut d = deck();
        d.connect(Connection::SVideo);
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        assert_eq!(d.pipeline.params().output.connection, Connection::SVideo);
        d.face(TvSettings { kind: TvKind::Lcd, ..TvSettings::default() });
        assert_eq!((d.pipeline.params().output.connection, d.pipeline.params().decoder.yc_separation), (Connection::SVideo, YcSeparation::Comb3d));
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

    /// 再生中にテレビを点け直しても、ヘッドは自分のアジマスのトラックに乗ったままでいる
    #[test]
    fn the_heads_stay_on_track_while_nobody_watches() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        // 自動トラッキングが落ち着くまで待つ
        (0..900).for_each(|_| d.step());
        for unseen in [1, 2, 3, 4, 5] {
            (0..unseen).for_each(|_| d.step());
            for _ in 0..4 {
                d.align();
                d.step();
                let rf = d.probe().rf.unwrap();
                assert!(rf > 0.9, "{unseen} フィールド見なかったあと: {rf}");
                assert_eq!(d.fields & 1, d.pipeline.field_index() & 1, "映像の偶奇はヘッドと同じ");
                d.picture(true);
            }
        }
    }

    #[test]
    fn the_light_model_keeps_the_picture_and_the_noise_bars() {
        let mut d = deck();
        d.connect(Connection::SVideo);
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        let model = |d: &Deck| d.pipeline.params().tape.luma_model;
        // 画面全体の明るさの平均と、隣り合う行の違い (ノイズバーと雑音で増える)
        let measure = |d: &mut Deck| {
            (0..40).for_each(|_| {
                d.align();
                d.step();
                d.picture(true);
            });
            let f = d.pipeline.output();
            let (w, n) = (f.width * 4, f.data.len() as f64);
            let mean = f.data.iter().map(|v| *v as f64).sum::<f64>() / n;
            let rough = f.data.iter().zip(&f.data[w..]).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / n;
            (mean, rough)
        };
        let full = measure(&mut d);
        d.set_light(true);
        assert_eq!((model(&d), d.status().mode), (LumaModel::Simple, "play"));
        let light = measure(&mut d);
        assert!((full.0 - light.0).abs() < 8.0, "明るさは変わらない: {full:?} {light:?}");
        d.press(Button::Ff);
        let cue = measure(&mut d);
        assert!(cue.1 > light.1 * 1.3, "早送りではノイズバーが出る: {light:?} {cue:?}");
        // テープを入れ替えても、つなぎ方と一緒に残る
        d.swap("demo-cg");
        until(&mut d, "insert", 4000);
        assert_eq!((model(&d), d.pipeline.params().output.connection), (LumaModel::Simple, Connection::SVideo));
        d.set_light(false);
        assert_eq!(model(&d), LumaModel::Fm);
    }

    #[test]
    fn a_blank_tape_waits_and_shows_blue() {
        let mut d = deck();
        let id = d.library.lock().unwrap().slot(1);
        d.insert(&id);
        until(&mut d, "stop", 2000);
        d.press(Button::Play);
        until(&mut d, "play", 300);
        assert!(matches!(d.output(), Output::Tape), "はじめは砂嵐");
        (0..120).for_each(|_| d.step());
        assert!(matches!(d.output(), Output::Color(BLUE)));
    }

    #[test]
    fn the_menu_rewrites_the_tape_and_the_picture() {
        let mut d = deck();
        d.connect(Connection::SVideo);
        d.insert("demo-fireworks");
        until(&mut d, "play", 4000);
        let keys = |d: &mut Deck, b: &[Button]| b.iter().for_each(|b| d.press(*b));
        use Button::*;
        keys(&mut d, &[Left]);
        assert!(!d.status().menu, "決定ボタンで開く");
        let faded = d.pipeline.params().tape.color_under_level;
        // TAPE: 傷みを 1 つ上げ、年を 2 つ戻す
        keys(&mut d, &[Enter, Up, Enter, Right, Down, Left, Left]);
        let card = d.library.lock().unwrap().card("demo-fireworks").unwrap();
        assert_eq!((card.wear, card.year), (45.0, 1989), "42 からは 45 に合わせる");
        assert_eq!(d.edited.as_deref(), Some("demo-fireworks"));
        assert!(d.pipeline.params().tape.color_under_level < faded, "古くすると色があせる");
        keys(&mut d, &[Right, Right]);
        assert_eq!(d.library.lock().unwrap().card("demo-fireworks").unwrap().year, 1991);
        // PICTURE: 明るさ
        keys(&mut d, &[Back, Down, Enter, Right, Right]);
        assert_eq!(d.settings.brightness, 2);
        assert_eq!(d.library.lock().unwrap().settings(), d.settings);
        assert_eq!(d.pipeline.params().output.connection, Connection::SVideo);
        // TRACKING: 手動にして動かし、自動に戻すと合わせ直す
        keys(&mut d, &[Back, Down, Enter, Enter, Down, Right]);
        assert!(!d.pipeline.params().deck.auto_tracking && d.manual > 0.0);
        d.step();
        assert!(!d.status().searching);
        keys(&mut d, &[Up, Enter]);
        assert!(d.manual == 0.0 && d.status().searching);
        keys(&mut d, &[Back, Back]);
        assert!(!d.status().menu && d.status().mode == "play");
    }

    #[test]
    fn the_menu_switches_the_tape_speed() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        let sp = d.pipeline.params().tape.clone();
        let jitter = d.pipeline.params().transport.jitter_samples;
        use Button::*;
        // TAPE: SPEED
        [Enter, Up, Enter, Up].into_iter().for_each(|b| d.press(b));
        let mut last = sp.luma_bw_mhz;
        for (speed, name) in [(TapeSpeed::Lp, "LP"), (TapeSpeed::Ep, "EP")] {
            d.press(Right);
            let p = d.pipeline.params();
            assert_eq!(p.deck.tape_speed, speed);
            assert!(p.tape.luma_bw_mhz < last && p.transport.jitter_samples > jitter, "遅いほど画質が落ちる");
            last = p.tape.luma_bw_mhz;
            assert_eq!((d.status().tape_speed, d.edited.take().as_deref()), (speed, Some("demo-bars")));
            assert_eq!(d.library.lock().unwrap().card("demo-bars").unwrap().speed, speed);
            assert!(d.menu().unwrap().lines().any(|l| l.contains("SPEED<pos=") && l.contains(&format!(">{name}"))));
        }
        // 閉じた後の、再生中の表示
        [Back, Back].into_iter().for_each(|b| d.press(b));
        [Pause, Play].into_iter().for_each(|b| d.press(b));
        assert!(d.status().mode == "play" && d.menu().unwrap().contains("EP  "), "{:?}", d.menu());
        // 決定で標準に回り、左で 3 倍に回る
        [Enter, Up, Enter, Up, Enter].into_iter().for_each(|b| d.press(b));
        assert_eq!(d.status().tape_speed, TapeSpeed::Sp);
        // 再生したぶん、ごくわずかに傷んでいる
        assert!((d.pipeline.params().tape.luma_bw_mhz - sp.luma_bw_mhz).abs() < 0.01);
        d.press(Left);
        assert_eq!(d.status().tape_speed, TapeSpeed::Ep);
        // 入れ直しても残る
        d.swap("demo-bars");
        until(&mut d, "insert", 4000);
        assert_eq!(d.pipeline.params().deck.tape_speed, TapeSpeed::Ep);
    }

    #[test]
    fn the_menu_switches_the_tape_format() {
        let mut d = deck();
        d.insert("demo-bars");
        until(&mut d, "play", 4000);
        let vhs = d.pipeline.params().clone();
        assert_eq!((d.status().tape_format, vhs.tape.format), (Format::Vhs, rarvs_ntsc::params::TapeFormat::Vhs));
        use Button::*;
        // TAPE: FORMAT
        [Enter, Up, Enter, Up, Up, Right].into_iter().for_each(|b| d.press(b));
        let p = d.pipeline.params();
        assert_eq!(p.tape.format, rarvs_ntsc::params::TapeFormat::Svhs);
        assert!(p.tape.luma_bw_mhz > vhs.tape.luma_bw_mhz * 1.5 && p.tape.fm_white_mhz > vhs.tape.fm_white_mhz);
        assert_eq!(p.output.connection, vhs.output.connection, "テレビとの線は、さしてあるまま");
        assert_eq!((d.status().tape_format, d.edited.take().as_deref()), (Format::Svhs, Some("demo-bars")));
        assert_eq!(d.library.lock().unwrap().card("demo-bars").unwrap().format, Format::Svhs);
        assert!(d.menu().unwrap().lines().any(|l| l.contains("FORMAT<pos=") && l.contains(">S-VHS")));
        // 閉じた後の、再生中の表示
        [Back, Back, Pause, Play].into_iter().for_each(|b| d.press(b));
        assert!(d.menu().unwrap().contains("S-VHS SP  "), "{:?}", d.menu());
        // 入れ直しても残り、決定で戻る
        d.swap("demo-bars");
        until(&mut d, "insert", 4000);
        assert_eq!(d.pipeline.params().tape.format, rarvs_ntsc::params::TapeFormat::Svhs);
        [Enter, Up, Enter, Up, Up, Enter].into_iter().for_each(|b| d.press(b));
        assert_eq!(d.status().tape_format, Format::Vhs);
        assert!(!d.menu().unwrap().contains("S-VHS"));
    }

    #[test]
    fn tapes_wear_out_in_the_chosen_time() {
        for (life, still) in [(5, false), (6000, false), (6000, true)] {
            let mut d = deck();
            d.settings.tape_life = life;
            d.insert("demo-bars");
            until(&mut d, "play", 4000);
            if still {
                d.press(Button::Pause);
            }
            // 傷んだテープでも、丸めで止まらずに増える
            let t = d.tape.as_mut().unwrap();
            (t.wear, t.rub) = (70.0, 0.0);
            (0..1800).for_each(|_| d.step());
            let t = d.tape.as_ref().unwrap();
            let gained = t.wear as f64 - 70.0 + t.rub;
            let want = 100.0 * 1800.0 / FIELD_RATE / 60.0 / life as f64 * if still { STILL_WEAR } else { 1.0 };
            assert!((gained / want - 1.0).abs() < 0.02, "{life} 分: {gained} / {want}");
        }
    }

    /// 録画のフィールドを、入力を与えながら進める
    fn feed(d: &mut Deck, level: u8, fields: usize) {
        let mut f = RgbFrame::new(WIDTH, HEIGHT);
        f.data.fill(level);
        let f = Arc::new(f);
        for _ in 0..fields {
            d.feed(Some(f.clone()), &[0.25; 1602]);
            d.step();
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    #[test]
    fn rec_needs_a_tape_with_its_tab_and_a_signal() {
        let mut d = deck();
        d.power = true;
        d.settings.auto_play = false;
        let says = |d: &mut Deck| {
            d.press(Button::Rec);
            assert!(!d.status().recording);
            d.osd.clone().map(|o| o.0)
        };
        assert_eq!(says(&mut d).as_deref(), Some("NO TAPE"));
        d.insert("demo-bars");
        until(&mut d, "stop", 4000);
        feed(&mut d, 100, 1);
        assert_eq!(says(&mut d).as_deref(), Some("CANNOT REC"), "ほかの映像のテープには録れない");
        d.press(Button::Play);
        until(&mut d, "play", 4000);
        says(&mut d);
        assert_eq!(d.status().mode, "play", "再生中は何も起きない");
        let id = d.library.lock().unwrap().slot(1);
        d.swap(&id);
        until(&mut d, "insert", 4000);
        until(&mut d, "stop", 4000);
        d.feed(None, &[]);
        assert_eq!(says(&mut d).as_deref(), Some("NO SIGNAL"));
    }

    /// 漢字では、動作を右上、映像の名前を左上、カウンタを右下に書く
    #[test]
    fn the_kanji_captions_follow_the_preset() {
        crate::words::TESTING.set(true);
        crate::words::TESTING_KANJI.set(true);
        let mut d = deck();
        d.power = true;
        d.settings.auto_play = false;
        let state = |s: &str| format!("<pos=690,48><align=right><edge=black><height=1.3><spacing=3>{s}</spacing></height></edge>");
        let m = d.menu().unwrap();
        assert!(m.contains(&state("テープがありません")) && m.contains("<pos=64,52><edge=black>デッキ</edge>"), "{m}");
        d.insert("demo-bars");
        until(&mut d, "stop", 4000);
        d.press(Button::Play);
        let m = d.menu().unwrap();
        assert!(m.contains(&state("再生")) && m.contains("<pos=690,404><align=right><edge=black>0:0"), "{m}");
        assert!(m.contains("<pos=64,404><edge=black>標準</edge>"), "{m}");
        assert_eq!([TapeSpeed::Lp, TapeSpeed::Ep].map(speed_name), ["2倍", "3倍"]);
        d.press(Button::TrackUp);
        assert!(d.menu().unwrap().contains("<align=center><edge=black>トラッキング</edge>"));
        crate::words::TESTING_KANJI.set(false);
        assert!(d.menu().unwrap().contains("<pos=64,404><edge=black>SP   00h0"));
        crate::words::TESTING.set(false);
    }

    #[test]
    fn the_switch_chooses_the_picture() {
        let mut d = deck();
        feed(&mut d, 200, 1);
        d.press(Button::Source);
        assert_eq!((d.output(), d.source), (Output::Dead, Source::Deck), "電源が切れていれば動かない");
        d.power = true;
        assert_eq!(d.output(), Output::Color(BLUE), "デッキを選んでいて、テープは止まっている");
        assert!(d.menu().is_some_and(|m| m.contains("NO TAPE") && m.contains("DECK")));
        d.press(Button::Source);
        assert_eq!(d.output(), Output::Line);
        assert!(d.menu().is_some_and(|m| m.contains("LINE IN") && !m.contains("NO TAPE")));
        feed(&mut d, 200, OSD_FIELDS as usize);
        assert_eq!(d.menu(), None, "映像の上に出したままにしない");
        let mut a = [0.0; 1602];
        d.tape_audio(&mut a);
        assert_eq!(a[0], 0.25);
        (0..3).for_each(|_| _ = d.picture(true));
        let (f, _) = d.picture(true);
        assert!(f.data[(f.height / 2 * f.width + f.width / 2) * 4].abs_diff(200) < 25);
        d.insert("demo-bars");
        while d.status().mode != "play" {
            feed(&mut d, 200, 1);
        }
        assert_eq!((d.output(), d.source), (Output::Tape, Source::Deck), "再生すると、テープの映像に切り替わる");
        d.press(Button::Source);
        feed(&mut d, 200, 61);
        assert_eq!((d.output(), d.status().mode), (Output::Line, "play"), "テープを回したまま、入力を見る");
        d.feed(None, &[]);
        assert_eq!(d.output(), Output::Color(BLUE));
        assert!(d.menu().is_some_and(|m| m.contains("NO SIGNAL")));
        d.press(Button::Source);
        assert_eq!(d.output(), Output::Tape);
    }

    /// 空のテープに録り、一時停止を挟み、止めて、巻き戻して見る (ffmpeg が必要)
    #[test]
    fn a_blank_tape_records_and_plays_back() {
        let dir = std::env::temp_dir().join(format!("revhs-deck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut d = Deck::new(Arc::new(Mutex::new(Library::open_at(&dir))));
        let id = d.library.lock().unwrap().slot(2);
        d.insert(&id);
        until(&mut d, "stop", 4000);
        feed(&mut d, 100, 1);
        d.press(Button::Rec);
        assert!(d.status().recording && d.status().mode == "thread");
        while d.status().mode != "rec" {
            feed(&mut d, 100, 1);
        }
        feed(&mut d, 100, 60);
        assert_eq!((d.output(), d.source), (Output::Line, Source::Deck), "録っている映像が見える");
        d.press(Button::Source);
        assert_eq!((d.output(), d.source), (Output::Line, Source::Line), "切り替えても、録っている映像のまま");
        assert!(d.menu().is_some_and(|m| m.contains("<color=red>REC ●</color>")));
        d.press(Button::Source);
        d.press(Button::Ff);
        d.press(Button::Rec);
        assert_eq!(d.status().mode, "rec", "録画中は、ほかの動作に移らない");
        d.press(Button::Pause);
        let at = d.transport.position();
        feed(&mut d, 100, 20);
        assert_eq!((d.status().mode, d.transport.position()), ("rec_pause", at));
        d.press(Button::Pause);
        feed(&mut d, 180, 60);
        d.press(Button::Stop);
        assert!(!d.status().recording);
        until(&mut d, "stop", 400);
        while d.saving(&id) {
            d.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!((d.message.take(), d.edited.take()), (None, Some(id.clone())));
        let end = d.tape.as_ref().unwrap().reel.recorded_end();
        assert!((120..=150).contains(&end), "{end}");
        d.press(Button::Rew);
        until(&mut d, "stop", 600);
        d.press(Button::Play);
        until(&mut d, "play", 4000);
        assert_eq!(d.output(), Output::Tape);
        // 巻き戻さずに録ると、続きになる
        d.press(Button::Stop);
        until(&mut d, "stop", 400);
        d.transport.seek(5000.0);
        feed(&mut d, 60, 1);
        d.press(Button::Rec);
        while d.status().mode != "rec" {
            feed(&mut d, 60, 1);
        }
        assert!((d.transport.position() - end as f64) < 5.0, "何も録っていない所は空けない");
        // 録っているあいだに取り出しても、そこまでが残る
        feed(&mut d, 60, 40);
        d.press(Button::Eject);
        until(&mut d, "out", 600);
        d.take();
        while !d.saving.is_empty() {
            d.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let l = Library::load(&d.library, &id).unwrap();
        assert!(l.reel.recorded_end() >= end + 30, "{}", l.reel.recorded_end());
        drop((l, d));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slower_tape_holds_more() {
        let mut d = deck();
        let id = d.library.lock().unwrap().slot(1);
        d.insert(&id);
        until(&mut d, "stop", 4000);
        let sp = d.status().seconds;
        [Button::Enter, Button::Up, Button::Enter, Button::Up, Button::Left].into_iter().for_each(|b| d.press(b));
        let s = d.status();
        assert_eq!((s.tape_speed, s.seconds.round()), (TapeSpeed::Ep, sp.round() * 3.0));
        // DECK: REC TAPES
        [Button::Back, Button::Up, Button::Enter, Button::Up, Button::Right].into_iter().for_each(|b| d.press(b));
        assert!(d.restocked && d.library.lock().unwrap().settings().blanks == 6);
        let shelf = d.library.lock().unwrap().browse("");
        assert_eq!(shelf.tapes.iter().filter(|t| !t.id.starts_with("demo-")).count(), 6);
    }

    #[test]
    fn winding_stops_at_both_ends() {
        let mut d = deck();
        let id = d.library.lock().unwrap().slot(1);
        d.insert(&id);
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
            for (mode, noise) in [(Button::Play, 0), (Button::Play, 3), (Button::Ff, 0)] {
                d.settings.noise = noise;
                d.retune();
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
                eprintln!("{tape:>10} {mode:?} (ノイズ低減 {noise}): 中央 {:.1} ms, 95% {:.1} ms", times[90], times[171]);
            }
        }
    }
}
