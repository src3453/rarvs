//! 全体のパイプライン: RGB → コンポジット → テープ → 受像機 → RGBA。

use crate::adjust::InputAdjust;
use rarvs_tubecam::camera::{CameraInput, CameraSim};
use rarvs_fx::capture::{CaptureSim, CodecStats};
use rarvs_betacam::BetacamSim;
use rarvs_typec::TypeCSim;
use rarvs_composite::component::ComponentOut;
use rarvs_composite::decoder::{Decoder, ReceiverSignals};
use rarvs_fx::deinterlace::Deinterlacer;
use rarvs_dv::{DvFormat, DvSim, DvStats};
use rarvs_composite::encoder::{encode_field_full, encode_field_full_yiq, encode_field_yc, encode_field_yc_with_signal};
use rarvs_composite::frame::{Field, LinearFrame, RgbFrame, RgbaFrame, VideoFrame, YiqFrame};
use rarvs_composite::osd;
use rarvs_osd::{Osd, OsdScene, SceneInput, SharedDirector};
use crate::params::{Connection, DecoderParams, DigitalStill, OsdMode, OsdParams, Params};
use rarvs_fx::rf::RfSim;
use crate::still::StillMemory;
use crate::tape::{TapeScan, TapeSim};
use rarvs_composite::vbi::{Timecode, TimecodeClock};
use rarvs_core::timecode;
use rarvs_ld::{LdAddress, LdCode, LdReader};
use rarvs_fx::tbc::Tbc;
use crate::timing::Standard;
use rayon::prelude::*;
use std::time::Duration;
use web_time::Instant;

/// 放送受信側の RF の乱数系列をデッキ→テレビ側と分けるための値
const RF_BROADCAST_SEED: u64 = 0x5246_4252_4f41_4443;

/// 追加ダビング回数の上限
pub const MAX_DUBS: u32 = 15;
/// 世代ごとの乱数シードの間隔
const DUB_SEED_STEP: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Clone, Copy, Debug, Default)]
pub struct StageTimings {
    /// 入力映像の画質調整
    pub input: Duration,
    pub camera: Duration,
    pub encode: Duration,
    pub tape: Duration,
    pub rf: Duration,
    pub decode: Duration,
    pub capture: Duration,
}

impl StageTimings {
    pub fn total(&self) -> Duration {
        self.input + self.camera + self.encode + self.tape + self.rf + self.decode + self.capture
    }
}

pub struct Pipeline {
    params: Params,
    /// 入力映像の画質調整 (カメラの有無に関わらず先頭で掛ける)
    adjust: InputAdjust,
    camera: CameraSim,
    field: Field,
    tape: TapeSim,
    /// 2 世代目以降のダビング用デッキ (テープ・TBC)。コンポジット信号のまま次のテープへ通す
    dub_tapes: Vec<TapeSim>,
    dub_tbcs: Vec<Tbc>,
    /// DV の記録・再生 (デジタルのフォーマットのとき、アナログのテープの代わり)
    dv: DvSim,
    /// ベータカムのデッキ (ダビングの世代の順。アナログのテープの代わり)
    betacam: Vec<BetacamSim>,
    /// 1 インチ Type C のデッキ (ダビングの世代の順。アナログのテープの代わり)
    type_c: Vec<TypeCSim>,
    tbc: Tbc,
    /// デッキの色復調器 (コンポーネント・ダイレクト出力)
    component: ComponentOut,
    /// 放送受信 (テープの前) の RF
    rf_broadcast: RfSim,
    /// デッキ → テレビ (テープの後) の RF
    rf: RfSim,
    decoder: Decoder,
    deinterlacer: Deinterlacer,
    capture: CaptureSim,
    osd: Osd,
    /// OSD の要素 (文字・ドット絵・メーター)。段ごとの画像を持つ
    scene: OsdScene,
    /// OSD のページの進行役
    director: SharedDirector,
    /// 音声の左右のピーク (レベルメーター用)。None ならシミュレーションする
    audio_levels: Option<[f32; 2]>,
    /// デッキのメニュー表示 (キャラクタジェネレータ)。テープ再生後のコンポジット信号に重畳する
    menu: Osd,
    /// メニュー表示の内容 (None なら表示しない)
    menu_params: Option<OsdParams>,
    /// エンコーダに渡す映像信号の作業領域 (カメラなしの入力、OSD の焼き込み)
    video: VideoFrame,
    output: RgbaFrame,
    field_index: u64,
    /// 特殊再生の走査 (最後の世代のデッキに掛ける)
    scan: Option<TapeScan>,
    /// トラッキングのずれによるラインごとの RF レベル (最後の世代のデッキに掛ける。空 = ずれなし)
    tracking: Vec<f32>,
    /// デジタルスチルのメモリ (デッキの再生出力)
    still: StillMemory,
    /// メモリの絵を出す (一時停止中)
    still_hold: bool,
    /// デッキが停止しているとき、再生信号の代わりに出す色
    standby: Option<[u8; 3]>,
    /// 外から取り込んだ信号。エンコーダの出力の代わりに使う
    signal: Option<Field>,
    /// 入力のフレーム番号 (動画の再生位置)。None なら処理の通し番号
    timecode: Option<u64>,
    /// タイムコードの文字
    tcr: Osd,
    ld_reader: LdReader,
    /// 直前のフィールドが受像機のデコーダを通ったか
    decoded: bool,
    pub timings: StageTimings,
}

impl Pipeline {
    pub fn new(params: Params) -> Self {
        let std = params.tv();
        let (w, h) = std.image_size();
        let mut camera = CameraSim::default();
        camera.set_field_rate(std.field_rate);
        Self {
            params,
            adjust: InputAdjust::default(),
            camera,
            field: Field::new(std),
            tape: TapeSim::new(std),
            dub_tapes: Vec::new(),
            dub_tbcs: Vec::new(),
            dv: DvSim::new(DvFormat {
                active_width: std.active_width,
                frame_lines: std.frame_lines(),
                fs: std.fs,
                frame_rate: std.frame_rate(),
                pal: std.is_pal(),
            }),
            betacam: Vec::new(),
            type_c: Vec::new(),
            tbc: Tbc::new(std),
            component: ComponentOut::default(),
            rf_broadcast: RfSim::default(),
            rf: RfSim::default(),
            decoder: Decoder::new(std),
            deinterlacer: Deinterlacer::new(w, h),
            capture: CaptureSim::default(),
            osd: Osd::new(std),
            scene: OsdScene::new(std),
            director: SharedDirector::default(),
            audio_levels: None,
            menu: Osd::with_vcr_face(std),
            menu_params: None,
            video: VideoFrame::new(w, h),
            output: RgbaFrame::new(w, h),
            field_index: 0,
            scan: None,
            tracking: Vec::new(),
            still: StillMemory::default(),
            still_hold: false,
            standby: None,
            signal: None,
            timecode: None,
            tcr: Osd::new(std),
            ld_reader: LdReader::default(),
            decoded: false,
            timings: StageTimings::default(),
        }
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    /// パラメータを差し替える。テレビ方式 (228 周期ラインの切り替えを含む) が変わったときは内部状態を作り直す
    /// (画像サイズが変わるので、入力も [`Pipeline::input_size`] に合わせ直すこと)。
    pub fn set_params(&mut self, params: Params) {
        if !std::ptr::eq(params.tv(), self.field.std) {
            let index = self.field_index;
            let menu = self.menu_params.take();
            let director = self.director.clone();
            *self = Self::new(params);
            self.director = director;
            self.field_index = index;
            self.menu_params = menu;
        } else {
            self.params = params;
        }
    }

    /// OSD のページの進行役。使う側が [`rarvs_osd::Director::drive`] で進めなければ、1 フィールド処理するたびに進む
    pub fn director(&self) -> &SharedDirector {
        &self.director
    }

    /// 進行役を、ほかの経路の OSD と共有する
    pub fn set_director(&mut self, director: SharedDirector) {
        self.director = director;
    }

    /// デッキのメニュー表示 (OSD マークアップ) を設定する。None で消す。
    /// 内蔵の VCR 風ドットフォントで描き、テープ再生後のコンポジット信号に重畳する。
    /// 座標系・タグは通常の OSD と同じ ([`rarvs_osd::markup`])。
    pub fn set_menu(&mut self, markup: Option<String>) {
        self.menu_params = markup.map(|markup| OsdParams { enabled: true, markup, scale: 2, ..OsdParams::default() });
    }

    /// メニュー表示に、全角のかなと漢字 (jiskan16) を使えるようにするか。英数字と記号の形は変わらない
    pub fn set_menu_kanji(&mut self, on: bool) {
        self.menu.set_kanji(on);
    }

    /// 次のフィールドの走査の状態 (早送り・巻き戻し・スチル)。None で通常再生に戻す。
    /// 入力には、その走査で読める行を並べた画像を渡すこと ([`crate::tape::deck`])
    pub fn set_tape_scan(&mut self, scan: Option<TapeScan>) {
        self.scan = scan;
    }

    /// トラッキングのずれによるラインごとの RF レベル ([`crate::tape::tracking::rf_profile`])。空ならずれなし
    pub fn set_tracking(&mut self, rf: Vec<f32>) {
        self.tracking = rf;
    }

    /// デジタルスチル ([`crate::params::DeckParams::digital_still`]) のメモリの絵を出すか。false のあいだは再生出力を
    /// 書き込み続け、true にすると書き込みを止める。絵がまだ溜まっていなければ、溜まるまで再生出力をそのまま出す
    pub fn set_still_hold(&mut self, hold: bool) {
        self.still_hold = hold;
    }

    /// 次のフィールドの入力のフレーム番号 (タイムコードの元)。None なら処理の通し番号を使う
    pub fn set_timecode(&mut self, frame: Option<u64>) {
        self.timecode = frame;
    }

    /// 次のフィールドの音声の左右のピーク (0..1)。OSD のレベルメーターに使う。None ならシミュレーションする
    pub fn set_audio_levels(&mut self, levels: Option<[f32; 2]>) {
        self.audio_levels = levels;
    }

    /// 現在のテレビ方式
    pub fn standard(&self) -> &'static Standard {
        self.field.std
    }

    /// 入力画像の解像度 (幅, 高さ)。これに合わせておくと内部リサイズが不要になる
    pub fn input_size(&self) -> (usize, usize) {
        self.standard().image_size()
    }

    /// 出力画像の解像度 (幅, 高さ)。表示時に 4:3 へ引き伸ばす (NTSC のピクセルアスペクト比 ≒ 0.849)
    pub fn output_size(&self) -> (usize, usize) {
        self.standard().image_size()
    }

    /// 最終出力 (キャプチャが有効ならキャプチャ後の画像)
    pub fn output(&self) -> &RgbaFrame {
        match self.capture.output() {
            Some(o) if self.params.capture.enabled => o,
            _ => &self.output,
        }
    }

    /// 直前のフレームの圧縮の状態 (キャプチャ有効時)
    pub fn codec_stats(&self) -> Option<CodecStats> {
        (self.params.capture.enabled && self.params.capture.codec).then(|| self.capture.codec_stats())
    }

    /// 直前のフレームの DV の符号化・エラーの状態 (DV のフォーマットのとき)
    pub fn dv_stats(&self) -> Option<DvStats> {
        (self.params.tape.enabled && self.params.tape.format.is_digital()).then_some(self.dv.stats)
    }

    pub fn field_index(&self) -> u64 {
        self.field_index
    }

    /// 処理をせずに 1 フィールド進める。止めていた処理を、入力の偶奇に合わせて再開するときに使う
    pub fn skip_field(&mut self) {
        self.field_index += 1;
    }

    /// 1 フィールドぶん処理する。入力 1 枚 = 1 フィールド (NTSC なら 59.94 Hz)。
    pub fn process_field(&mut self, input: &RgbFrame) -> &RgbaFrame {
        let (w, h) = self.input_size();
        let resized;
        let input = if input.width == w && input.height == h {
            input
        } else {
            resized = input.resized(w, h);
            &resized
        };
        if InputAdjust::is_identity(&self.params.input) {
            self.run(CameraInput::Rgb(input), None);
            return self.output();
        }
        // run が &mut self を取るので、調整器を一時的に取り出す
        let t = Instant::now();
        let mut adjust = std::mem::take(&mut self.adjust);
        let adjusted = adjust.process_rgb(input, &self.params.input);
        let d = t.elapsed();
        self.run(CameraInput::Rgb(adjusted), None);
        self.adjust = adjust;
        self.timings.input = d;
        self.output()
    }

    /// シーンリニアな HDR 映像 (3DCG のレンダリング結果など) を 1 フィールドぶん処理する。
    /// 白を超える光も撮像管カメラ (コメットテール・焼き付き・ニー) にそのまま届く。
    /// カメラが無効なときは 0..1 で切ってガンマ 1/2.2 の 8 bit にしてから流す。
    pub fn process_field_linear(&mut self, input: &LinearFrame) -> &RgbaFrame {
        let (w, h) = self.input_size();
        let resized;
        let input = if input.width == w && input.height == h {
            input
        } else {
            resized = input.resized(w, h);
            &resized
        };
        if InputAdjust::is_identity(&self.params.input) {
            self.run(CameraInput::Linear(input), None);
            return self.output();
        }
        let t = Instant::now();
        let mut adjust = std::mem::take(&mut self.adjust);
        let adjusted = adjust.process_linear(input, &self.params.input);
        let d = t.elapsed();
        self.run(CameraInput::Linear(adjusted), None);
        self.adjust = adjust;
        self.timings.input = d;
        self.output()
    }

    /// YIQ テスト信号を入力し、RGB ガマットへの変換を通さずエンコーダへ渡す。
    pub fn process_field_yiq(&mut self, input: &YiqFrame) -> &RgbaFrame {
        assert_eq!((input.width, input.height), self.input_size());
        let placeholder = RgbFrame::new(1, 1);
        self.run(CameraInput::Rgb(&placeholder), Some(input));
        self.output()
    }

    /// デッキの停止中の 1 フィールド: カメラ・放送・テープを通さず、デッキが作る一色の画面を出す。
    /// メニュー表示はその上に重なり、接続の RF と受像機の劣化も受ける
    pub fn process_standby(&mut self, color: [u8; 3]) -> &RgbaFrame {
        self.standby = Some(color);
        self.run(CameraInput::Rgb(&RgbFrame::new(1, 1)), None);
        self.standby = None;
        self.output()
    }

    /// 取り込んだ信号 (コンポジットか Y/C) を 1 フィールドぶん処理する。カメラとエンコーダを通さず、テープを使うならテープへ、
    /// 使わないなら受像機への接続へ渡す。パラメータは [`Params::for_signal`] で直したものにしておくこと。
    /// フィールドの偶奇は通し番号に合わせておく ([`Pipeline::skip_field`])
    pub fn process_signal(&mut self, signal: &Field) -> &RgbaFrame {
        assert!(std::ptr::eq(signal.std, self.field.std), "信号のテレビ方式が設定と違う");
        self.signal = Some(signal.clone());
        self.run(CameraInput::Rgb(&RgbFrame::new(1, 1)), None);
        self.signal = None;
        self.output()
    }

    fn run(&mut self, src: CameraInput, yiq: Option<&YiqFrame>) -> &RgbaFrame {
        self.field.set_index(self.field_index);
        let p = &self.params;
        // デジタルスチル: アナログのテープの再生出力をメモリに溜める
        let still_mode = if p.deck.enabled && p.tape.enabled && !p.tape.format.is_digital() && self.standby.is_none() {
            p.deck.digital_still
        } else {
            DigitalStill::Off
        };
        if p.deck.digital_still == DigitalStill::Off {
            self.still.clear();
        }
        let held = self.still_hold && self.still.ready(still_mode);
        if held {
            // タイムコードも止めている絵のものにする
            self.timecode = self.still.number(still_mode);
        }
        let osd = (p.osd.enabled && self.osd.update(&p.osd, self.field_index)).then_some(p.osd.mode);
        let opacity = p.osd.opacity.clamp(0.0, 1.0);
        if p.osd.enabled {
            let frame = self.timecode.unwrap_or(self.field.frame);
            let timecode = p.timecode.clock().at(self.field.std, frame);
            let playout = self.director.lock().unwrap().follow(&p.osd, 1.0 / self.field.std.field_rate as f64);
            self.scene.update(&p.osd, &SceneInput { field_index: self.field_index, timecode, audio: self.audio_levels }, &playout);
        } else {
            self.scene.clear();
        }
        if p.timecode.enabled {
            self.tcr.share_face(&mut self.osd, &p.osd);
        }
        // 段ごとに重ねる画像 (マークアップの OSD、要素の順)
        let (markup_osd, scene) = (&self.osd, &self.scene);
        let layers = |stage: OsdMode| {
            [(osd == Some(stage)).then_some(&**markup_osd), scene.layer(stage)].into_iter().flatten()
        };
        let menu = self.menu_params.as_ref().is_some_and(|m| self.menu.update(m, self.field_index));

        // VITC には入力のフレーム番号から作った値を載せる (特殊再生では、そのとき読んでいるトラックの番号が渡ってくる)
        let mut vbi = std::borrow::Cow::Borrowed(&p.vbi);
        if vbi.enabled && vbi.vitc {
            let frame = self.timecode.unwrap_or(self.field.frame);
            vbi.to_mut().timecode = Some(p.timecode.clock().at(self.field.std, frame));
        }

        let tc = Instant::now();
        // 撮像管カメラ (OSD の日付などはカメラの後段で焼き込まれる)
        let standby = self.standby;
        let signal = self.signal.as_ref();
        let burn_osd = standby.is_none() && signal.is_none() && layers(OsdMode::Tape).next().is_some();
        // YIQ のテスト信号は画像を通らないので、焼き込みの指定でもデッキの出力に重ねる
        // 停止中は読むテープがないので、タイムコードは出さない
        let show_tcr = p.timecode.enabled && standby.is_none();
        // 表示するフィールド。止まったテープでは同じトラックを読み続けるので、出力のフィールドとは一致しない
        let tcr_field = if held {
            TcrField { parity: self.still.parity(still_mode, self.field.parity), still: true }
        } else {
            let track = self.scan.as_ref().and_then(|s| s.lines.iter().flatten().next()).map(|l| l.track);
            let still = self.scan.as_ref().is_some_and(|s| s.still);
            TcrField { parity: track.map_or(self.field.parity, |t| (t & 1) as u8), still }
        };
        let burn_tcr = show_tcr && p.timecode.burn && yiq.is_none() && signal.is_none();
        let burn = burn_osd || burn_tcr;
        if let Some(c) = standby {
            self.video.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&c.map(|v| v as f32 / 255.0)));
        } else if signal.is_some() {
            // 画像は使わない
        } else if p.camera.enabled && yiq.is_none() {
            let cam = self.camera.process(src, &p.camera, p.seed, self.field_index);
            if burn {
                self.video.data.copy_from_slice(&cam.data);
            }
        } else if yiq.is_none() {
            match src {
                CameraInput::Rgb(f) => self.video.copy_from_rgb(f),
                CameraInput::Linear(f) => self.video.copy_from_linear(f),
            }
        }
        let burned_yiq = yiq.filter(|_| burn_osd).map(|f| {
            let mut f = f.clone();
            layers(OsdMode::Tape).for_each(|o| osd::burn_into_yiq(o, &mut f, opacity));
            f
        });
        let yiq = burned_yiq.as_ref().or(yiq);
        if burn_osd && yiq.is_none() {
            layers(OsdMode::Tape).for_each(|o| o.burn_into(&mut self.video, opacity));
        }
        if burn_tcr {
            burn_timecode(&mut self.tcr, p, self.timecode, self.scan.as_ref(), &self.field, &mut self.video);
        }
        let betacam = p.tape.enabled && p.tape.format.is_betacam();
        // デッキ (テープなしなら映像を出す機器) → 受像機の接続
        let connection = p.connection();
        // テープを通さないダイレクト接続: 映像をデジタルのまま受像機へ送る
        let digital_source = !p.tape.enabled && connection == Connection::Direct;
        // 画像のまま扱う経路では、YIQ のテスト信号を R'G'B' に直して渡す (0..1 では切らない)
        let as_picture = betacam || (digital_source && p.encoder.enabled);
        if let Some(yiq) = yiq.filter(|_| as_picture) {
            crate::betacam::yiq_to_rgb(yiq, &mut self.video);
        }
        let input = match self.camera.output() {
            Some(cam) if p.camera.enabled && !burn && standby.is_none() && !(as_picture && yiq.is_some()) => cam,
            _ => &self.video,
        };
        // DV: カメラの映像をデジタルのまま記録・再生する (アナログのテープ処理の代わり)
        let digital = p.tape.enabled && p.tape.format.is_digital();
        let type_c = p.tape.enabled && p.tape.format.is_direct_composite();
        let t0 = Instant::now();
        // ベータカム: 輝度と色差をコンポーネントのまま別のトラックに記録・再生する。コンポジットは再生後に作る
        let input = if digital && standby.is_none() {
            self.dv.process(input, self.field.parity, self.field.frame, &p.dv, p.seed)
        } else if betacam && standby.is_none() {
            let gens = 1 + p.dubs.min(MAX_DUBS) as usize;
            let std = self.field.std;
            crate::betacam::process(&mut self.betacam, gens, input, self.field_index, p, std, self.scan.as_ref(), &self.tracking, DUB_SEED_STEP)
        } else {
            input
        };
        let t_dv = Instant::now();
        let (mut t1, mut t1r, mut t2, mut t3) = (t_dv, t_dv, t_dv, t_dv);
        // 画面に描いた行の偶奇 (受像機が垂直同期から決める。画面が流れているとフィールドの偶奇と一致しない)
        let mut shown_parity = self.field.parity;
        // DV とベータカム、テープなしのダイレクト出力は映像をそのまま出す (アナログの信号を作らない)
        let encoded = signal.is_some()
            || p.encoder.enabled && !((digital || betacam || digital_source) && connection == Connection::Direct);
        // 色差を副搬送波に載せずに持っている機器のコンポーネント出力。色差の帯域を狭めない
        let wide_component =
            (betacam || !p.tape.enabled) && connection == Connection::Component && standby.is_none() && signal.is_none();
        self.decoded = encoded;
        if encoded {
            let svideo = connection.separates_yc();
            // デジタルスチルのメモリには Y/C を分けたまま入れる (Type C はコンポジットしかない)
            let split = svideo || (still_mode != DigitalStill::Off && !type_c);
            if let Some(signal) = signal {
                self.field.set_separate(signal.separate);
                self.field.data.copy_from_slice(&signal.data);
                if signal.separate {
                    self.field.chroma.copy_from_slice(&signal.chroma);
                    // Y/C のまま渡せるのは、テープを通さずに S 端子より上の接続を使うときだけ
                    if p.tape.enabled || !svideo {
                        merge_yc(&mut self.field);
                    }
                }
                // 画像には焼き込めないので、信号に重ねてから記録する
                for o in layers(OsdMode::Tape) {
                    osd::insert(o, &mut self.field, opacity);
                }
            } else if standby.is_some() {
                // 停止中の画面はデッキの中で作る
                self.field.set_separate(svideo);
                encode_field_yc(input, &mut self.field, &p.encoder);
            } else if digital {
                // DV デッキはデジタルの映像から直接 Y/C (またはコンポジット) を作る
                self.field.set_separate(svideo);
                encode_field_yc_with_signal(input, &mut self.field, &p.encoder, &p.signal, p.seed);
            } else if betacam {
                // 再生したコンポーネント信号から、デッキの中で出力端子の信号を作る。帰線区間のデータも通る
                self.field.set_separate(split);
                let encoder = crate::betacam::output_encoder(&p.encoder, svideo, connection == Connection::Component);
                encode_field_full(input, &mut self.field, &encoder, &p.signal, &vbi, p.seed);
            } else {
                // テープを通さないなら、ここが受像機につなぐ出力端子。テープにはコンポジットで入れる
                self.field.set_separate(svideo && !p.tape.enabled);
                let wide;
                let encoder = if wide_component {
                    wide = crate::betacam::output_encoder(&p.encoder, true, true);
                    &wide
                } else {
                    &p.encoder
                };
                // 帰線区間の VBI データ・試験信号も送出側で載せる
                if let Some(yiq) = yiq {
                    encode_field_full_yiq(yiq, &mut self.field, encoder, &p.signal, &vbi, p.seed);
                } else {
                    encode_field_full(input, &mut self.field, encoder, &p.signal, &vbi, p.seed);
                }
            }
            t1 = Instant::now();
            // 放送受信: 受信時の劣化ごとテープに記録される (デッキ→テレビの RF とは独立した雑音)。
            // DV とベータカムはカメラの映像を直接記録するので対象外
            if p.rf.enabled && p.rf.placement.before_tape() && !digital && !betacam && standby.is_none() {
                self.rf_broadcast.process(&mut self.field, &p.rf, p.seed ^ RF_BROADCAST_SEED);
            }
            t1r = Instant::now();
            // アナログのテープは再生時に Y/C を分けて出す
            if signal.is_none() || p.tape.enabled {
                self.field.set_separate(split);
            }
            if type_c && standby.is_none() {
                // コンポジット信号のまま FM 記録する。TBC は再生機に内蔵
                let gens = 1 + p.dubs.min(MAX_DUBS) as usize;
                crate::typec::process(&mut self.type_c, gens, &mut self.field, p, self.scan.as_ref(), &self.tracking, DUB_SEED_STEP);
            } else if p.tape.enabled && !digital && !betacam && standby.is_none() {
                // 多重コピー: 再生したコンポジット信号をデコードせず、そのまま次のデッキで録画・再生する。
                // 同期信号・バースト・時間軸の乱れが世代ごとに積み重なる。途中の世代はコンポジットで受け渡し、
                // 最後の世代だけ接続 (S 端子など) に従う
                let gens = 1 + p.dubs.min(MAX_DUBS) as usize;
                let std = self.field.std;
                self.dub_tapes.resize_with(gens - 1, || TapeSim::new(std));
                self.dub_tbcs.resize_with(gens - 1, || Tbc::new(std));
                for g in 0..gens {
                    let last = g + 1 == gens;
                    self.field.set_separate(split && last);
                    // 世代ごとに別の乱数列 (ドロップアウトや揺れは毎回違う)
                    let seed = p.seed ^ (g as u64).wrapping_mul(DUB_SEED_STEP);
                    let (tape, tbc) = if g == 0 {
                        (&mut self.tape, &mut self.tbc)
                    } else {
                        (&mut self.dub_tapes[g - 1], &mut self.dub_tbcs[g - 1])
                    };
                    tape.set_tape_speed(p.deck.tape_speed);
                    tape.set_scan(if last { self.scan.clone() } else { None });
                    tape.set_tracking(if last { &self.tracking } else { &[] });
                    tape.process(&mut self.field, &p.tape, &p.transport, seed);
                    // 再生機の TBC (デッキの OSD はその後で重ねる)
                    if p.tbc.enabled {
                        tbc.process(&mut self.field, &p.tbc, seed);
                    }
                }
            }
            // タイムコードリーダー: 再生信号の VITC か、LaserDisc のコードを読む。なければ (読めなければ) 再生位置から作り、表示で区別する
            let read_tcr = show_tcr && !burn_tcr;
            let mut read = ReadCode::default();
            if held {
                read = self.still.read(&mut self.field, still_mode, p.deck.still_bits);
            } else {
                // メモリには、表示を後から入れても使えるように、いつも値を残す
                if read_tcr || still_mode != DigitalStill::Off {
                    read = ReadCode { vitc: rarvs_composite::vbi::read_vitc(&self.field), ld: self.ld_reader.read(&self.field) };
                }
                if still_mode != DigitalStill::Off {
                    self.still.write(&self.field, read, self.timecode);
                }
            }
            if self.field.separate && !svideo {
                // Y/C を分けて運んだぶんを、コンポジットの出力端子の手前で足す
                merge_yc(&mut self.field);
            }
            if read_tcr {
                // DV のタイムコードは VITC ではなくサブコードにあるので、読めなかったことにはしない
                let value = if digital && read.timecode(&p.timecode.clock(), self.field.std).is_none() { Tcr::Position } else { Tcr::Read(read) };
                if update_tcr(&mut self.tcr, p, value, self.timecode, tcr_field, &self.field) {
                    osd::insert(&self.tcr, &mut self.field, opacity);
                }
            }
            // デッキ OSD は再生信号に同期してテープ後の出力へ混ぜる。後段の RF・復調処理は受ける。
            for o in layers(OsdMode::Composite) {
                osd::insert(o, &mut self.field, opacity);
            }
            if menu {
                osd::insert(&self.menu, &mut self.field, 1.0);
            }
            t2 = Instant::now();
            if p.rf.enabled && p.rf.placement.after_tape() {
                self.rf.process(&mut self.field, &p.rf, p.seed);
            }
            if wide_component {
                self.component.process_wide(&mut self.field, crate::betacam::COMPONENT_CHROMA_MHZ);
            } else if matches!(connection, Connection::Component | Connection::Direct) && self.field.separate {
                // デッキの色復調器で Y, Pb, Pr にする
                self.component.process(&mut self.field);
            }
            if p.av_cable() {
                rarvs_composite::cable::process(&mut self.field, &p.cable, p.seed);
            }
            t3 = Instant::now();
            let direct_params;
            let decoder_params = if connection == Connection::Direct {
                direct_params = direct_decoder_params(p);
                &direct_params
            } else {
                &p.decoder
            };
            shown_parity = self.decoder.decode_field(
                &self.field,
                decoder_params,
                p.tape.enabled && !digital && !betacam && !type_c && standby.is_none(),
                &mut self.output,
            );
            if connection == Connection::Direct {
                rarvs_composite::component::subsample_rows(&mut self.output, shown_parity, p.output.direct_sampling);
            }
            if let Some(m) = rarvs_composite::whitepoint::display_matrix(p.encoder.white_point, p.decoder.white_point) {
                rarvs_composite::whitepoint::apply_rows(&mut self.output, shown_parity, &m);
            }
        } else {
            // コンポジットを通さない: 映像をデジタルのまま出す (DV なら FireWire 取り込み・HDMI 出力)
            write_field(input, self.field.parity, &mut self.output);
            if p.encoder.enabled && connection == Connection::Direct {
                rarvs_composite::component::subsample_rows(&mut self.output, self.field.parity, p.output.direct_sampling);
            }
        }
        self.deinterlacer.process_field(
            &mut self.output,
            self.field_index,
            shown_parity,
            p.output.deinterlace,
            &p.output.deinterlace_params,
        );
        let t4 = Instant::now();
        // 受像機の字幕デコーダ (画面に重ねる文字なので、インターレース解除の後に描く)
        // ダイレクト (HDMI) は VBI を運ばないので字幕・文字放送は出ない
        let vbi_shown = encoded && connection != Connection::Direct;
        if vbi_shown && p.decoder.caption_display {
            self.decoder.captions().render(&mut self.output, self.field_index);
        }
        if vbi_shown && p.decoder.teletext_display {
            self.decoder.teletext().render(&mut self.output, self.field_index);
        }
        // コンポジット経路がない場合だけ、OSD をデジタル映像へ直接重ねる。
        if !encoded {
            if show_tcr && !burn_tcr && update_tcr(&mut self.tcr, p, Tcr::Position, self.timecode, tcr_field, &self.field) {
                self.tcr.burn_into_rgba(&mut self.output, opacity);
            }
            for o in layers(OsdMode::Composite) {
                o.burn_into_rgba(&mut self.output, opacity);
            }
            if menu {
                self.menu.burn_into_rgba(&mut self.output, 1.0);
            }
        }
        if osd == Some(OsdMode::Capture) && p.capture.enabled {
            self.osd.burn_into_rgba(&mut self.output, opacity);
        }
        // 要素はキャプチャを使わないときも、その位置 (受像機の出力) に重ねる
        if let Some(o) = self.scene.layer(OsdMode::Capture) {
            o.burn_into_rgba(&mut self.output, opacity);
        }
        if p.capture.enabled {
            self.capture.process(&self.output, &p.capture, p.seed, self.field_index, self.field.std.frame_rate());
        }
        let last = match self.capture.output_mut() {
            Some(o) if p.capture.enabled => o,
            _ => &mut self.output,
        };
        for o in layers(OsdMode::Direct) {
            o.burn_into_rgba(last, opacity);
        }
        let t5 = Instant::now();

        self.timings =
            StageTimings { input: Duration::ZERO, camera: t0 - tc, encode: t1 - t_dv, tape: (t_dv - t0) + (t2 - t1r), rf: (t1r - t1) + (t3 - t2), decode: t4 - t3, capture: t5 - t4 };
        self.field_index += 1;
        self.output()
    }

    /// 最終フィールドのコンポジット信号 (デバッグ・波形表示用)
    pub fn composite(&self) -> &Field {
        &self.field
    }

    /// 最終フィールドの受像機の中の Y・C・Pb・Pr (波形表示用)。アナログの信号を通さない接続では None
    pub fn receiver_signals(&self) -> Option<ReceiverSignals> {
        self.decoded.then(|| self.decoder.signals()).flatten()
    }
}

/// Y と C を足してコンポジットにする
fn merge_yc(field: &mut Field) {
    field.data.par_iter_mut().zip(&field.chroma).for_each(|(y, c)| *y += c);
    field.set_separate(false);
}

/// 再生信号から読んだ VITC と LaserDisc のコード
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ReadCode {
    pub vitc: Option<Timecode>,
    pub ld: LdCode,
}

impl ReadCode {
    /// タイムコードにした値。VITC がなければ、LaserDisc の位置を先頭からのフレーム数にして `clock` で数える
    fn timecode(&self, clock: &TimecodeClock, s: &Standard) -> Option<Timecode> {
        self.vitc.or_else(|| Some(clock.at(s, self.ld.address?.frame(s))))
    }
}

/// LaserDisc の置換。`{ld}` = CAV はピクチャ番号 (5 桁)、CLV は時:分:秒.フレーム、`{chapter}` = チャプタ (2 桁)。
/// どちらも桁数を付けられる (`{ld:1}` = ゼロ埋めなし。CLV の時間には効かない)。読めなければ `-` を並べる
fn expand_ld(code: &LdCode, key: &str) -> Option<String> {
    let (name, digits) = key.split_once(':').map_or((key, None), |(n, d)| (n, Some(d)));
    match name {
        "ld" => match code.address {
            Some(LdAddress::Picture(n)) => timecode::pad(n as u64, digits, 5),
            Some(LdAddress::Time { hours, minutes, detail }) => {
                let tail = detail.map_or(String::new(), |(s, f)| format!(":{s:02}.{f:02}"));
                Some(format!("{hours}:{minutes:02}{tail}"))
            }
            None => Some("-----".into()),
        },
        "chapter" => code.chapter.map_or(Some("--".into()), |c| timecode::pad(c as u64, digits, 2)),
        _ => None,
    }
}

/// LaserDisc のプレイヤーの出力に重ねるタイムコード ([`rarvs_ld::LdSim::process_with`] で使う)
pub struct LdTimecode {
    osd: Osd,
    reader: LdReader,
}

impl LdTimecode {
    pub fn new(std: &'static Standard) -> Self {
        Self { osd: Osd::new(std), reader: LdReader::default() }
    }

    /// 再生信号のコードを読んで、同じ信号に表示を重ねる
    pub fn overlay(&mut self, field: &mut Field, p: &Params) {
        if !p.timecode.enabled {
            return;
        }
        let code = ReadCode { vitc: None, ld: self.reader.read(field) };
        if update_tcr(&mut self.osd, p, Tcr::Read(code), None, TcrField { parity: field.parity, still: false }, field) {
            osd::insert(&self.osd, field, p.osd.opacity.clamp(0.0, 1.0));
        }
    }
}

/// 表示するタイムコードの出どころ
#[derive(Clone, Copy)]
enum Tcr {
    /// 再生信号から読んだ値。読めていなければ再生位置から作り、見出しの `{tcr}` を `T*R` にする
    Read(ReadCode),
    /// 再生信号を通さず、再生位置から作る
    Position,
}

/// 表示するフィールド
#[derive(Clone, Copy)]
struct TcrField {
    parity: u8,
    /// スチルで止まっている。このときだけ `{field:*}` で第 2 フィールドに印を付ける
    still: bool,
}

/// タイムコードの表示を描く。フォント・文字サイズ・日時などは OSD の設定を使う。`frame` は入力のフレーム番号、`shown` はその中のフィールド
fn update_tcr(osd: &mut Osd, p: &Params, value: Tcr, frame: Option<u64>, shown: TcrField, field: &Field) -> bool {
    let t = &p.timecode;
    let clock = t.clock();
    let code = match value {
        Tcr::Read(code) => code,
        Tcr::Position => ReadCode::default(),
    };
    let read = code.timecode(&clock, field.std);
    let tc = read.unwrap_or_else(|| clock.at(field.std, frame.unwrap_or(field.frame)));
    // 読めないときの見出しは、ソニーのベータカムのデッキと同じ
    let label = if read.is_none() && matches!(value, Tcr::Read(_)) { "T*R" } else { "TCR" };
    let text = tc.substitute_marked(field.std, shown.parity, label, shown.still, &|key| expand_ld(&code.ld, key), &t.format.replace("\\n", "\n"));
    let anchor = t.position.anchor();
    let align = ["left", "center", "right"][anchor.0 as usize];
    let bg = if t.background { "black" } else { "none" };
    let markup = format!("<pos=0,0><align={align}><edge=black><bg={bg}>{text}</bg></edge>");
    let osd_params = OsdParams {
        enabled: true,
        markup,
        ..p.osd.clone()
    };
    osd.update_anchored(&osd_params, field.index, anchor, (t.margin_x as i32, t.margin_y as i32))
}

/// 録画する映像にタイムコードを焼き込む。特殊再生では画像の行ごとに録画したフィールドが違うので、
/// それぞれのフィールドに焼き込まれていた文字の行を拾う (文字もノイズバーのところで切り替わる)
fn burn_timecode(osd: &mut Osd, p: &Params, frame: Option<u64>, scan: Option<&TapeScan>, field: &Field, video: &mut VideoFrame) {
    let opacity = p.osd.opacity.clamp(0.0, 1.0);
    let Some(scan) = scan else {
        if update_tcr(osd, p, Tcr::Position, frame, TcrField { parity: field.parity, still: false }, field) {
            osd.burn_into(video, opacity);
        }
        return;
    };
    let mut tracks: Vec<i64> = scan.lines.iter().flatten().map(|l| l.track).collect();
    tracks.sort_unstable();
    tracks.dedup();
    for t in tracks {
        if update_tcr(osd, p, Tcr::Position, Some(t.max(0) as u64 / 2), TcrField { parity: (t & 1) as u8, still: false }, field) {
            let own = scan.lines.iter().enumerate().filter_map(|(y, l)| l.filter(|l| l.track == t).map(|l| (y, l.line)));
            osd.burn_lines_into(video, opacity, own);
        }
    }
}

/// ダイレクト (HDMI) 接続のときの受像機側の処理: デッキの中のデジタイザが同期を取って標本化し、
/// 受像機はデジタルのまま表示する。受像機のアナログ処理 (輪郭補正・色相・ブラウン管のガンマ・発振器の揺れ) は通らない。
/// 画質調整 (コントラスト・明るさ・色の濃さ)、白色点、デッキの再生 NR はそのまま効く
fn direct_decoder_params(p: &Params) -> DecoderParams {
    let d = &p.decoder;
    DecoderParams {
        setup: p.encoder.setup,
        white_point: d.white_point,
        contrast: d.contrast,
        brightness: d.brightness,
        saturation: d.saturation,
        ynr_strength: d.ynr_strength,
        dnr_strength: d.dnr_strength,
        dnr_motion_threshold_ire: d.dnr_motion_threshold_ire,
        nr_bits: d.nr_bits,
        gamma: 2.2,
        hue_deg: 0.0,
        luma_shelf_db: 0.0,
        chroma_shelf_db: 0.0,
        vertical_position: 0.0,
        caption_display: false,
        teletext_display: false,
        ..DecoderParams::default()
    }
}

/// 映像信号 (0..1) の今のフィールドのラインを出力画像へ書く。
fn write_field(src: &VideoFrame, parity: u8, out: &mut RgbaFrame) {
    let (w, h) = (out.width, out.height);
    debug_assert_eq!((src.width, src.height), (w, h));
    let parity = parity as usize;
    out.data.par_chunks_mut(w * 4).enumerate().for_each(|(row, o)| {
        if row % 2 != parity {
            return;
        }
        let sr = row.min(h - 1);
        let s = &src.data[sr * w * 3..(sr + 1) * w * 3];
        for (o, s) in o.chunks_exact_mut(4).zip(s.chunks_exact(3)) {
            for c in 0..3 {
                o[c] = (s[c] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
            o[3] = 255;
        }
    });
}

#[cfg(test)]
mod osd_stage_tests {
    use super::*;
    use crate::params::{OsdContent, OsdElement, OsdText};

    fn draw(stage: OsdMode, yiq: bool, edit: fn(&mut Params)) -> Vec<u8> {
        let mut p = Params::default();
        p.osd.enabled = true;
        p.osd.markup.clear();
        p.osd.elements = vec![OsdElement {
            stage,
            x: 30.0,
            y: 40.0,
            size: 8,
            color: "white".into(),
            edge: String::new(),
            content: OsdContent::Text(OsdText { text: "■■■".into() }),
            ..Default::default()
        }];
        edit(&mut p);
        let mut pipe = Pipeline::new(p);
        let (w, h) = pipe.input_size();
        for _ in 0..4 {
            if yiq {
                pipe.process_field_yiq(&YiqFrame { width: w, height: h, data: vec![[0.0; 3]; w * h] });
            } else {
                pipe.process_field(&RgbFrame::new(w, h));
            }
        }
        pipe.output().data.clone()
    }

    fn white(v: &[u8]) -> usize {
        v.chunks_exact(4).filter(|p| p[0] > 180 && p[1] > 180 && p[2] > 180).count()
    }

    /// どの段・経路でも要素が見える。素通しになるのは最後の段だけ
    #[test]
    fn elements_show_at_every_stage() {
        let routes: [fn(&mut Params); 4] = [
            |_| {},
            |p| p.capture.enabled = true,
            |p| p.encoder.enabled = false,
            |p| p.tape.enabled = false,
        ];
        for (i, edit) in routes.into_iter().enumerate() {
            for stage in [OsdMode::Tape, OsdMode::Composite, OsdMode::Capture, OsdMode::Direct] {
                let n = white(&draw(stage, false, edit));
                assert!(n > 2000, "{i} {stage:?} {n}");
            }
        }
        assert!(white(&draw(OsdMode::Tape, true, |_| {})) > 2000);
        let pure = |stage| draw(stage, false, |_| {}).chunks_exact(4).filter(|p| p[..3] == [255; 3]).count();
        assert!(pure(OsdMode::Direct) > 2000 && pure(OsdMode::Direct) > 2 * pure(OsdMode::Tape));
    }
}

#[cfg(test)]
mod standby_tests {
    use super::*;

    /// 停止中はどの経路でも一色になり、メニュー表示は残る
    #[test]
    fn standby_is_a_flat_color() {
        let routes: [fn(&mut Params); 4] = [
            |_| {},
            |p| p.tape.dropout_rate = 0.5,
            |p| p.camera.enabled = true,
            |p| p.encoder.enabled = false,
        ];
        for (i, edit) in routes.into_iter().enumerate() {
            let mut p = Params::default();
            (p.timecode.enabled, p.timecode.burn) = (true, i == 0);
            edit(&mut p);
            let mut pipe = Pipeline::new(p);
            let (w, h) = pipe.input_size();
            let mut img = RgbFrame::new(w, h);
            img.data.fill(200);
            for _ in 0..4 {
                pipe.process_field(&img);
            }
            for _ in 0..6 {
                pipe.process_standby([16, 24, 192]);
            }
            let flat = pipe.output().data.clone();
            let blue = |v: &[u8]| v.chunks_exact(4).filter(|p| p[2] > 120 && p[0] < 90 && p[1] < 90).count();
            assert!(blue(&flat) > w * h * 9 / 10, "{i}: {}", blue(&flat));
            pipe.set_menu(Some("<pos=100,100><size=3>STOP".into()));
            for _ in 0..4 {
                pipe.process_standby([16, 24, 192]);
            }
            assert!(blue(&pipe.output().data) + 500 < blue(&flat), "{i}");
        }
    }

    /// トラッキングのずれは、外れた側の端に雑音を出す。ずれがなければ元と同じ
    #[test]
    fn tracking_shift_adds_noise_at_one_edge() {
        let run = |offset: f32| {
            let mut p = Params::default();
            (p.encoder.enabled, p.tape.enabled) = (true, true);
            let mut pipe = Pipeline::new(p.clone());
            let (w, h) = pipe.input_size();
            let mut img = RgbFrame::new(w, h);
            img.data.fill(128);
            pipe.set_tracking(crate::tape::tracking::rf_profile(&p.deck, offset, pipe.standard().raster_lines));
            for _ in 0..4 {
                pipe.process_field(&img);
            }
            let out = pipe.output().data.clone();
            let spread = |rows: std::ops::Range<usize>| {
                let v: Vec<f32> = out[rows.start * w * 4..rows.end * w * 4].chunks_exact(4).map(|p| p[1] as f32).collect();
                let m = v.iter().sum::<f32>() / v.len() as f32;
                (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
            };
            (spread(h / 10..h / 4), spread(h * 7 / 10..h * 9 / 10))
        };
        let (none, down, up) = (run(0.0), run(0.6), run(-0.6));
        assert!(down.1 > 3.0 * none.1 && down.1 > 2.0 * down.0, "{none:?} {down:?}");
        assert!(up.0 > 3.0 * none.0 && up.0 > 2.0 * up.1, "{none:?} {up:?}");
    }

    /// 業務用デッキの補償: ノイズバーの中は、バーのすぐ上のラインの縦縞が続いてから灰色になり、砂嵐が残らない
    #[test]
    fn noise_bars_are_filled_with_the_last_line_then_gray() {
        use crate::params::TapeFormat;
        for format in [TapeFormat::Vhs, TapeFormat::BetacamSp, TapeFormat::TypeC] {
            let run = |bars: bool| {
                let mut p = Params::default();
                (p.encoder.enabled, p.tape.enabled, p.tape.format) = (true, true, format);
                if format == TapeFormat::BetacamSp {
                    (p.tape.fm_sync_mhz, p.tape.fm_white_mhz, p.tape.fm_channel_mhz) = (6.8, 8.8, 14.0);
                }
                if format == TapeFormat::TypeC {
                    (p.tape.fm_sync_mhz, p.tape.fm_white_mhz, p.tape.fm_channel_mhz) = (7.06, 10.0, 16.0);
                    p.tape.writing_speed_mps = 25.59;
                    p.tape.luma_bw_mhz = 5.5;
                }
                p.tape.dropout_rate = 0.0;
                (p.tape.doc_noise_bars, p.tape.doc_gray, p.tape.doc_max_lines) = (bars, true, 10.0);
                let mut pipe = Pipeline::new(p);
                let (w, h) = pipe.input_size();
                let mut img = RgbFrame::new(w, h);
                // 左が黒、右が白
                img.data.chunks_exact_mut(3).enumerate().for_each(|(i, px)| px.fill(if i % w < w / 2 { 20 } else { 230 }));
                let rl = pipe.standard().raster_lines;
                // ライン 100..150 で RF がない
                pipe.set_tracking((0..rl).map(|l| if (100..150).contains(&l) { 0.02 } else { 1.0 }).collect());
                for _ in 0..6 {
                    pipe.process_field(&img);
                }
                let s = pipe.standard();
                let first = s.active_raster_index(0);
                let out = pipe.output().data.clone();
                // ラスタのライン l の、左右それぞれの平均と標準偏差
                move |l: usize, right: bool| {
                    let x0 = if right { w * 6 / 10 } else { w / 10 };
                    let row = 2 * (l - first) * w;
                    let v: Vec<f32> = (x0..x0 + w * 3 / 10).map(|x| out[(row + x) * 4 + 1] as f32).collect();
                    let m = v.iter().sum::<f32>() / v.len() as f32;
                    (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt())
                }
            };
            let (on, off) = (run(true), run(false));
            let (held, gray, after) = ((on(105, false), on(105, true)), (on(130, false), on(130, true)), (on(170, false), on(170, true)));
            eprintln!("{format:?}: held {held:?} gray {gray:?} after {after:?} / off {:?}", off(130, false));
            assert!(held.1.0 - held.0.0 > 120.0, "{format:?}: {held:?}");
            // 雑音の乗ったラインを引き伸ばしていない
            assert!(held.0.1 < 15.0 && held.1.1 < 15.0, "{format:?}: {held:?}");
            assert!((gray.1.0 - gray.0.0).abs() < 12.0 && (90.0..170.0).contains(&gray.0.0), "{format:?}: {gray:?}");
            assert!(after.1.0 - after.0.0 > 120.0, "{format:?}: {after:?}");
            assert!(off(130, false).1 > 4.0 * gray.0.1.max(1.0), "{format:?}: {:?} {gray:?}", off(130, false));
        }
    }
}

#[cfg(test)]
mod dub_tests {
    use super::*;

    fn run(dubs: u32) -> Vec<u8> {
        let mut p = Pipeline::new(Params { dubs, ..Params::default() });
        let (w, h) = p.input_size();
        let mut img = RgbFrame::new(w, h);
        for (i, px) in img.data.chunks_exact_mut(3).enumerate() {
            let x = (i % w) / 40 % 2 == 0;
            px.fill(if x { 230 } else { 30 });
        }
        for _ in 0..4 {
            p.process_field(&img);
        }
        p.output().data.clone()
    }

    #[test]
    fn dubbing_accumulates_degradation() {
        let (a, b, c) = (run(0), run(0), run(3));
        assert_eq!(a, b, "same params must be deterministic");
        assert_ne!(a, c, "extra dubs must change the output");
    }
}

#[cfg(test)]
mod timecode_tests {
    use super::*;
    use crate::params::{LumaModel, TapeFormat, TimecodePosition, TvStandard};

    /// VHS を通した信号から VITC を読める (Simple / FM、NTSC / PAL)。テープに VITC がなければ読まない
    #[test]
    fn vitc_survives_the_tape() {
        for standard in [TvStandard::Ntsc, TvStandard::Pal] {
            for luma in [LumaModel::Simple, LumaModel::Fm] {
                let mut p = Params { standard, ..Params::default() };
                (p.encoder.enabled, p.tape.enabled, p.tape.luma_model) = (true, true, luma);
                (p.vbi.enabled, p.vbi.vitc) = (true, true);
                let mut pipe = Pipeline::new(p.clone());
                let (w, h) = pipe.input_size();
                let img = RgbFrame::new(w, h);
                let mut ok = 0;
                for i in 0..20 {
                    pipe.set_timecode(Some(54_321 + i));
                    pipe.process_field(&img);
                    let want = Timecode::from_frame(pipe.standard(), 54_321 + i);
                    match rarvs_composite::vbi::read_vitc(&pipe.field) {
                        Some(t) if t == want => ok += 1,
                        Some(t) => panic!("{standard:?} {luma:?}: {t} != {want}"),
                        None => {}
                    }
                }
                assert!(ok >= 15, "{standard:?} {luma:?}: {ok}/20");
                p.vbi.vitc = false;
                pipe.set_params(p);
                pipe.process_field(&img);
                assert_eq!(rarvs_composite::vbi::read_vitc(&pipe.field), None);
            }
        }
    }

    /// VITC を読めなければ `{tcr}` が `T*R` になり、値は再生位置から出し続ける。VITC を読まない経路では `TCR` のまま
    #[test]
    fn unread_vitc_shows_an_asterisk() {
        let shown = |format: &str, edit: fn(&mut Params)| {
            let mut p = Params::default();
            (p.encoder.enabled, p.tape.enabled) = (true, true);
            (p.vbi.enabled, p.vbi.vitc) = (true, true);
            (p.timecode.enabled, p.timecode.format) = (true, format.into());
            edit(&mut p);
            let mut pipe = Pipeline::new(p);
            let (w, h) = pipe.input_size();
            for _ in 0..4 {
                pipe.set_timecode(Some(1234));
                pipe.process_field(&RgbFrame::new(w, h));
            }
            // 表示した文字だけを、信号に重ねる前の画像で比べる
            let mut v = VideoFrame::new(w, h);
            pipe.tcr.burn_into(&mut v, 1.0);
            v.data
        };
        let burn: fn(&mut Params) = |p| p.timecode.burn = true;
        let (good, bad) = (shown("TCR {tc}", burn), shown("T*R {tc}", burn));
        assert!(good != bad);
        type Edit = fn(&mut Params);
        let cases: [(&str, bool, Edit); 7] = [
            ("VITC あり", true, |_| {}),
            ("VITC なし", false, |p| p.vbi.vitc = false),
            ("VBI なし", false, |p| p.vbi.enabled = false),
            ("雑音", false, |p| p.tape.luma_noise_ire = 80.0),
            ("焼き込み", true, |p| (p.timecode.burn, p.vbi.vitc) = (true, false)),
            ("DV", true, |p| p.tape.format = TapeFormat::Dv),
            ("コンポジットなし", true, |p| p.encoder.enabled = false),
        ];
        for (name, read, edit) in cases {
            assert!(shown("{tcr} {tc}", edit) == *if read { &good } else { &bad }, "{name}");
        }
    }

    /// `{field:*}` は通常再生では出ず、スチルで第 2 フィールドのトラックに止まったときだけ付く。ほかの文字は動かさない
    #[test]
    fn second_field_gets_an_asterisk() {
        use crate::tape::deck::LineSource;
        let fields = |tail: &str, track: Option<(i64, bool)>| -> Vec<Vec<f32>> {
            let mut p = Params::default();
            (p.encoder.enabled, p.tape.enabled) = (true, true);
            // 雑音で読み取りが切り替わらないよう、VITC を読まない書式で比べる
            (p.timecode.enabled, p.timecode.format) = (true, format!("{{tc}}{tail}"));
            let mut pipe = Pipeline::new(p);
            let (w, h) = pipe.input_size();
            (0..4)
                .map(|_| {
                    pipe.set_timecode(Some(617));
                    pipe.set_tape_scan(track.map(|(track, still)| TapeScan {
                        rf: vec![1.0; pipe.standard().raster_lines],
                        skew: vec![0.0; pipe.standard().raster_lines],
                        head_switch: pipe.standard().raster_lines,
                        lines: (0..h).map(|line| Some(LineSource { track, line })).collect(),
                        locked: false,
                        still,
                    }));
                    pipe.process_field(&RgbFrame::new(w, h));
                    let mut v = VideoFrame::new(w, h);
                    pipe.tcr.burn_into(&mut v, 1.0);
                    v.data
                })
                .collect()
        };
        let (plain, star) = (&fields(" ", None)[0], &fields("*", None)[0]);
        assert!(plain != star);
        let check = |track, want: [bool; 4]| {
            let got: Vec<bool> = fields("{field:*}", track).iter().map(|v| {
                assert!(v == plain || v == star, "{track:?}");
                v == star
            }).collect();
            assert_eq!(got, want, "{track:?}");
        };
        check(None, [false; 4]);
        check(Some((1235, false)), [false; 4]);
        check(Some((1234, true)), [false; 4]);
        check(Some((1235, true)), [true; 4]);
    }

    /// LaserDisc の信号では、ディスクの番号と、それを変換したタイムコードを出す。LD シミュレータの出力にも重なる
    #[test]
    fn laserdisc_address_is_shown_and_converted() {
        use rarvs_ld::{LdDiscType, LdFormat, LdParams, LdSim};
        for (disc_type, native) in [(LdDiscType::Cav, "43609"), (LdDiscType::Clv, "0:24:15.01")] {
            let mut ld = LdParams::default();
            (ld.disc.disc_type, ld.disc.chapter) = (disc_type, 44);
            let mut p = Params::default();
            (p.encoder.enabled, p.tape.enabled) = (true, false);
            p.timecode.enabled = true;
            let s = p.tv();
            let (w, h) = s.image_size();
            let text = |p: &Params, format: &str, code: Option<ReadCode>| {
                let mut p = p.clone();
                p.timecode.format = format.into();
                let mut osd = Osd::new(s);
                let mut v = VideoFrame::new(w, h);
                let value = code.map_or(Tcr::Position, Tcr::Read);
                update_tcr(&mut osd, &p, value, Some(0), TcrField { parity: 1, still: false }, &Field::new(s));
                osd.burn_into(&mut v, 1.0);
                v.data
            };
            let mut sim = LdSim::new(LdFormat::ntsc(w));
            let mut pipe = Pipeline::new(p.clone());
            let mut code = ReadCode::default();
            let mut display = LdTimecode::new(s);
            let input = VideoFrame::new(w, h);
            for parity in 0..2 {
                sim.process_with(&input, parity, 43_608, &ld, 1, |f| {
                    code.ld = display.reader.read(f);
                    pipe.set_timecode(Some(7));
                    pipe.process_signal(f);
                });
            }
            assert_eq!(pipe.ld_reader.read(&Field::new(s)), code.ld, "{disc_type:?}");
            assert_eq!(code.timecode(&p.timecode.clock(), s).unwrap().to_string(), "00:24:15;02");
            assert!(text(&p, "{ld} CH{chapter} {tcr} {tc}", Some(code)) == text(&p, &format!("{native} CH44 TCR 00:24:15;02"), None), "{disc_type:?} {code:?}");
            // 開始値も効く。読めなければ番号は出さない
            p.timecode.start = "01:00:00:00".into();
            let want = p.timecode.clock().at(s, 43_608).to_string();
            assert!(want.starts_with("01:24:15") && text(&p, "{tc}", Some(code)) == text(&p, &want, None));
            assert!(text(&p, "{tcr} {ld} {chapter}", Some(ReadCode::default())) == text(&p, "T*R ----- --", None));
            // シミュレータの出力に重なる
            let mut shown = |on: bool| {
                p.timecode.enabled = on;
                let mut display = LdTimecode::new(s);
                sim.process_with(&input, 0, 43_608, &ld, 1, |f| display.overlay(f, &p)).data.clone()
            };
            assert!(shown(true) != shown(false));
        }
    }

    /// 開始値と数え方は VITC にも載り、VITC を読んだ表示と再生位置から作った表示が同じになる
    #[test]
    fn vitc_carries_the_clock() {
        let mut p = Params::default();
        (p.encoder.enabled, p.tape.enabled) = (true, false);
        (p.vbi.enabled, p.vbi.vitc) = (true, true);
        (p.timecode.drop_frame, p.timecode.start) = (false, "10:00:00:00".into());
        let clock = p.timecode.clock();
        let mut pipe = Pipeline::new(p);
        let (w, h) = pipe.input_size();
        let img = RgbFrame::new(w, h);
        // 入力の位置があるとき・ないとき (処理の通し番号)
        for n in [Some(1800), None] {
            pipe.set_timecode(n);
            pipe.process_field(&img);
            let read = rarvs_composite::vbi::read_vitc(&pipe.field).unwrap();
            assert_eq!(read, clock.at(pipe.standard(), n.unwrap_or(pipe.field.frame)));
            assert!(!read.drop_frame && read.hours == 10);
        }
    }

    /// 書式を展開し、枠を画面の端から余白ぶん離して置く (方式で画像の大きさが違っても同じ)
    #[test]
    fn format_and_margins() {
        for standard in [TvStandard::Ntsc, TvStandard::Pal] {
            let mut p = Params { standard, ..Params::default() };
            (p.timecode.margin_x, p.timecode.margin_y) = (30, 20);
            p.timecode.format = "{hh}{mm}{ss}{sep}{ff}\\nA".into();
            let field = Field::new(p.tv());
            let (w, h) = p.tv().image_size();
            // 文字の枠 (左, 上, 右, 下): 白い画像で黒くなった範囲
            let mut bounds = |position| {
                p.timecode.position = position;
                let mut osd = Osd::new(p.tv());
                let mut v = VideoFrame::new(w, h);
                v.data.fill(1.0);
                assert!(update_tcr(&mut osd, &p, Tcr::Position, Some(1800), TcrField { parity: 0, still: false }, &field));
                osd.burn_into(&mut v, 1.0);
                let hit: Vec<_> = (0..w * h).filter(|i| v.data[3 * i] < 0.5).map(|i| (i % w, i / w)).collect();
                let x = hit.iter().map(|p| p.0);
                let y = hit.iter().map(|p| p.1);
                (x.clone().min().unwrap(), y.clone().min().unwrap(), w - 1 - x.max().unwrap(), h - 1 - y.max().unwrap())
            };
            let near = |a: usize, b: usize| a.abs_diff(b) <= 2;
            let b = bounds(TimecodePosition::TopLeft);
            assert!(near(b.0, 30) && near(b.1, 20), "{b:?}");
            let b = bounds(TimecodePosition::BottomRight);
            assert!(near(b.2, 30) && near(b.3, 20), "{b:?}");
            let b = bounds(TimecodePosition::Bottom);
            assert!(b.0.abs_diff(b.2) <= 4 && near(b.3, 20), "{b:?}");
        }
    }

    /// フォント・文字サイズ・不透明度は OSD の設定に従う (OSD 自体の表示がオフでも)
    #[test]
    fn inherits_the_osd_settings() {
        let field = Field::new(Params::default().tv());
        let draw = |edit: fn(&mut Params)| {
            let mut p = Params::default();
            edit(&mut p);
            let (w, h) = p.tv().image_size();
            let mut v = VideoFrame::new(w, h);
            burn_timecode(&mut Osd::new(p.tv()), &p, Some(1800), None, &field, &mut v);
            v.data
        };
        let base = draw(|_| {});
        let lit = |d: &[f32]| d.iter().filter(|&&v| v > 0.5).count();
        assert!(lit(&base) > 0);
        assert!(lit(&draw(|p| p.osd.scale = 3)) > lit(&base) * 3 / 2);
        const FONT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../rarvs-osd/fonts/rarvs_osd.ttf");
        assert_ne!(draw(|p| p.osd.font = FONT.into()), base);
        assert!(draw(|p| p.osd.opacity = 0.0).iter().all(|&v| v == 0.0));
        assert_eq!(draw(|p| p.osd.markup = "X".into()), base);
    }

    /// 特殊再生で焼き込んだ文字は、行ごとに録画したフレームのものになる
    #[test]
    fn burned_text_follows_the_tracks() {
        use crate::tape::deck::LineSource;
        let mut p = Params::default();
        p.timecode.burn = true;
        let field = Field::new(p.tv());
        let (w, h) = p.tv().image_size();
        let mut osd = Osd::new(p.tv());
        let mut one = |n: u64| {
            let mut v = VideoFrame::new(w, h);
            burn_timecode(&mut osd, &p, Some(n), None, &field, &mut v);
            v
        };
        let (a, b) = (one(100), one(2222));
        assert_ne!(a.data, b.data);
        let lines = (0..h).map(|y| (y != 420).then_some(LineSource { track: if y < 425 { 200 } else { 4445 }, line: y })).collect();
        let mut v = VideoFrame::new(w, h);
        burn_timecode(&mut osd, &p, None, Some(&TapeScan { lines, ..Default::default() }), &field, &mut v);
        for y in 0..h {
            let r = y * w * 3..(y + 1) * w * 3;
            let want = if y == 420 { vec![0.0; w * 3] } else if y < 425 { a.data[r.clone()].to_vec() } else { b.data[r.clone()].to_vec() };
            assert_eq!(v.data[r], want, "{y}");
        }
    }
}
