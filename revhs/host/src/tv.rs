//! テレビ。ビデオ入力ではデッキの出力を、チャンネルではアンテナの信号を受ける。
//!
//! 放送も、番組をコアの RF 経路に通して受信する。何も来ていないチャンネルは、雑音だけを復調した砂嵐になる。

use crate::media::{FIELD_RATE, HEIGHT, Reel, WIDTH, sample_at};
use crate::osd::Key;
use crate::programs;
use crate::words::caption;
use rarvs_fx::audio::AudioProcessor;
use rarvs_ntsc::params::{AudioMode, Connection, MotionFallback, Params, RfParams, RfPlacement, YcSeparation};
use rarvs_ntsc::{Pipeline, RgbFrame, RgbaFrame};
use rarvs_tape::deck::LineSource;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHANNELS: u8 = 12;
/// 音量と明るさの上限。明るさは真ん中が標準
const LEVEL_MAX: u8 = 30;
/// 走査の広さの幅 [%]。正なら絵の端が枠に隠れ (オーバースキャン)、負なら絵のまわりに黒い縁が出る (アンダースキャン)
const SCAN_MAX: i8 = 12;
/// 電源を入れたときに、入力の名前を出しておく長さ [フィールド]。管面が温まって絵が見えてくるまでのぶん、長めにする
const WARM_UP: u32 = 330;
/// メニューを触らないまま放っておくと閉じる [フィールド]
const MENU_FIELDS: u32 = 60 * 60;

/// 電源を切っても残るテレビの設定。`settings.json` の `tv` に置く
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TvSettings {
    pub overscan: i8,
    pub kind: TvKind,
    /// 液晶テレビの Y/C 分離。ブラウン管のテレビでは使わないが、取り替えても覚えておく
    pub yc: YcMode,
    /// ワイドの液晶テレビの、4:3 の映像の映し方
    pub fit: Fit,
}

/// 台に置いてあるテレビ
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TvKind {
    /// ブラウン管
    #[default]
    Crt,
    /// 4:3 の液晶
    Lcd,
    /// 16:9 の液晶
    Wide,
}

/// 16:9 の画面に、4:3 の映像をどう映すか
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// 4:3 のまま。左右が空く
    #[default]
    Normal,
    /// 形を保って横幅いっぱいに広げる。上下が切れる
    Zoom,
    /// 横に引き伸ばして、画面いっぱいにする
    Full,
}

impl Fit {
    fn step(self, dir: i8) -> Self {
        match (self, dir) {
            (Self::Normal, 1) | (Self::Full, -1) => Self::Zoom,
            (Self::Zoom, 1) => Self::Full,
            (Self::Zoom, -1) => Self::Normal,
            _ => self,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Normal => caption("ﾉｰﾏﾙ", "ノーマル", "NORMAL"),
            Self::Zoom => caption("ｽﾞｰﾑ", "ズーム", "ZOOM"),
            Self::Full => caption("ﾌﾙ", "フル", "FULL"),
        }
    }
}

/// 液晶テレビのメニューで選ぶ Y/C 分離
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum YcMode {
    /// 1 本のラインの中だけで、周波数で分ける
    #[serde(rename = "1d")]
    One,
    /// 上下のラインとも比べる
    #[serde(rename = "2d")]
    Two,
    /// 止まっているところは前のコマと、動くところは上下のラインと比べる
    #[default]
    #[serde(rename = "3d")]
    Three,
}

impl YcMode {
    fn step(self, dir: i8) -> Self {
        match (self, dir) {
            (Self::One, 1) | (Self::Three, -1) => Self::Two,
            (Self::Two, 1) => Self::Three,
            (Self::Two, -1) => Self::One,
            _ => self,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::One => caption("1ｼﾞｹﾞﾝ", "1次元", "1D"),
            Self::Two => caption("2ｼﾞｹﾞﾝ", "2次元", "2D"),
            Self::Three => caption("3ｼﾞｹﾞﾝ", "3次元", "3D"),
        }
    }
}

impl TvSettings {
    /// コンポジット信号から輝度と色を分ける回路。ブラウン管のほうは、いつもフィルターだけの簡単なもの
    pub fn separation(self) -> YcSeparation {
        match (self.kind, self.yc) {
            (TvKind::Crt, _) | (_, YcMode::One) => YcSeparation::Notch,
            (_, YcMode::Two) => YcSeparation::Adaptive2d,
            (_, YcMode::Three) => YcSeparation::Comb3d,
        }
    }
}

/// Y/C 分離の回路を入れる。S 映像端子から来た信号は、もともと分かれているので通らない
pub fn separate(how: YcSeparation, p: &mut Params) {
    p.decoder.yc_separation = how;
    // 3 次元のときの、動くところの分け方
    p.decoder.motion_fallback = MotionFallback::Adaptive2d;
}

impl Default for TvSettings {
    fn default() -> Self {
        Self { overscan: 5, kind: TvKind::Crt, yc: YcMode::default(), fit: Fit::default() }
    }
}

/// テレビのメニューの項目
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Scan,
    Yc,
    Fit,
}

impl TvKind {
    /// メニューに出る項目
    fn rows(self) -> &'static [Row] {
        match self {
            Self::Crt => &[Row::Scan],
            Self::Lcd => &[Row::Scan, Row::Yc],
            Self::Wide => &[Row::Scan, Row::Yc, Row::Fit],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TvButton {
    Power,
    Input,
    ChUp,
    ChDown,
    VolUp,
    VolDown,
    Mute,
    BrightUp,
    BrightDown,
    Menu,
}

/// デッキからの映像をつなぐ線。音声は別の線なので、差し替えても切れない
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cable {
    /// 黄色の映像端子 (コンポジット)
    Composite,
    /// S 映像端子 (輝度と色を分けて送る)
    SVideo,
}

impl Cable {
    pub fn connection(self) -> Connection {
        match self {
            Cable::Composite => Connection::Composite,
            Cable::SVideo => Connection::SVideo,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Cable::Composite => caption("ﾋﾞﾃﾞｵ 1", "ビデオ 1", "VIDEO 1"),
            Cable::SVideo => caption("Sﾋﾞﾃﾞｵ 1", "Sビデオ 1", "S-VIDEO 1"),
        }
    }
}

/// 抜き差しの瞬間に、接点がついたり離れたりする様子 (残りフィールドの桁が 1 なら触れている)
const CHATTER: u32 = 0b1_0110_0101_1010;
pub const CHATTER_FIELDS: u32 = 13;

/// 端子がつながっているか。`loose` は、接点が落ち着くまでのフィールド数
pub fn touching(loose: u32, plugged: bool) -> bool {
    if loose > 0 { CHATTER >> (loose - 1) & 1 == 1 } else { plugged }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct TvStatus {
    pub kind: TvKind,
    pub power: bool,
    /// ビデオ入力 (デッキ) を映している
    pub video: bool,
    pub channel: u8,
    pub volume: u8,
    pub mute: bool,
    /// 管面の明るさ (0..=30)。どの入力にも効く
    pub brightness: u8,
    /// 縦横それぞれの、枠に隠れる割合 [%]。負なら、まわりに空く割合
    pub overscan: i8,
    /// テレビのメニューを開いている。文字は `osd` に入れる
    pub menu: bool,
    /// ささっている映像の線。抜けていれば None
    pub cable: Option<Cable>,
    /// 液晶テレビの Y/C 分離
    pub yc: YcMode,
    /// ワイドの液晶テレビの、4:3 の映像の映し方
    pub fit: Fit,
}

/// 配信モードの画面で、まとめて変えられる値
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Panel {
    pub volume: u8,
    pub mute: bool,
    pub brightness: u8,
    pub overscan: i8,
    pub yc: YcMode,
    pub fit: Fit,
}

/// 放送している局: (チャンネル, 番組, 受信レベル [dB], 雑音 [IRE], ゴースト)
const STATIONS: [(u8, &str, f32, f32, f32); 4] =
    [(1, "weather", 0.0, 2.5, 0.10), (4, "highway", -10.0, 3.0, 0.22), (8, "aquarium", -4.0, 2.5, -0.16), (10, "bars", -17.0, 3.0, 0.08)];

struct Air {
    channel: u8,
    pipeline: Pipeline,
    audio: AudioProcessor,
    reel: Option<Reel>,
    /// 合わせた瞬間に放送していたところ [トラック]
    start: i64,
}

pub struct Tv {
    pub status: TvStatus,
    /// メニューで選んでいる項目
    row: Row,
    air: Option<Air>,
    frame: RgbFrame,
    osd: Option<(String, u32)>,
    /// 接点が落ち着くまで [フィールド]
    loose: u32,
}

impl Tv {
    pub fn new(settings: TvSettings) -> Self {
        Self {
            status: TvStatus {
                kind: settings.kind,
                power: false,
                video: true,
                channel: 1,
                volume: 14,
                mute: false,
                brightness: LEVEL_MAX / 2,
                overscan: settings.overscan.clamp(-SCAN_MAX, SCAN_MAX),
                menu: false,
                cable: Some(Cable::Composite),
                yc: settings.yc,
                fit: settings.fit,
            },
            row: Row::Scan,
            air: None,
            frame: RgbFrame::new(WIDTH, HEIGHT),
            osd: None,
            loose: 0,
        }
    }

    pub fn settings(&self) -> TvSettings {
        TvSettings { overscan: self.status.overscan, kind: self.status.kind, yc: self.status.yc, fit: self.status.fit }
    }

    /// テレビを取り替える。線、電源、選んでいる入力は、前のテレビから引き継ぐ
    pub fn swap(&mut self, to: TvKind) {
        if self.status.kind == to {
            return;
        }
        self.status.kind = to;
        self.rewire();
        self.status.menu = false;
        self.osd = self.status.power.then(|| (self.source(), WARM_UP));
    }

    /// 音量のつまみで決まる倍率。画面側の `audio.ts` の `setTv` と同じ
    pub fn gain(&self) -> f32 {
        let s = &self.status;
        if s.power && !s.mute { (s.volume as f32 / LEVEL_MAX as f32).powf(1.6) * 2.4 } else { 0.0 }
    }

    /// 電源を入れて、デッキの映像を映す
    pub fn watch_video(&mut self) {
        if !self.status.power {
            self.press(TvButton::Power);
        }
        if !self.status.video {
            self.press(TvButton::Input);
        }
        if self.status.cable.is_none() {
            self.plug(Some(Cable::Composite));
        }
    }

    /// 音量や明るさを、画面に出さずに変える
    pub fn adjust(&mut self, to: Panel) {
        let s = &mut self.status;
        (s.volume, s.mute, s.brightness) = (to.volume.min(LEVEL_MAX), to.mute, to.brightness.min(LEVEL_MAX));
        (s.overscan, s.yc, s.fit) = (to.overscan.clamp(-SCAN_MAX, SCAN_MAX), to.yc, to.fit);
        self.rewire();
        if self.status.menu {
            self.show_menu();
        }
    }

    /// 受信中の放送に、いまの Y/C 分離を効かせる
    fn rewire(&mut self) {
        let how = self.settings().separation();
        if let Some(air) = &mut self.air {
            let mut p = air.pipeline.params().clone();
            separate(how, &mut p);
            air.pipeline.set_params(p);
        }
    }

    /// 映像の線を差し替える・抜く
    pub fn plug(&mut self, cable: Option<Cable>) {
        if self.status.cable == cable {
            return;
        }
        self.status.cable = cable;
        self.loose = CHATTER_FIELDS;
        if self.status.power && self.status.video && cable.is_some() {
            self.status.menu = false;
            self.osd = Some((self.input_name().to_owned(), 150));
        }
    }

    /// デッキの映像が届いているか
    pub fn signal(&self) -> bool {
        touching(self.loose, self.status.cable.is_some())
    }

    fn input_name(&self) -> &'static str {
        self.status.cable.unwrap_or(Cable::Composite).name()
    }

    /// いま映しているもの: 入力の名前か、チャンネルの番号
    fn source(&self) -> String {
        match self.status {
            TvStatus { video: true, .. } => self.input_name().to_owned(),
            s => s.channel.to_string(),
        }
    }

    pub fn press(&mut self, b: TvButton) {
        let s = &mut self.status;
        // ほかのボタンを押すと、メニューは閉じる
        let menu = std::mem::take(&mut s.menu);
        if b == TvButton::Power {
            s.power = !s.power;
            self.osd = s.power.then(|| (self.source(), WARM_UP));
            return;
        }
        if !s.power {
            return;
        }
        match b {
            TvButton::Input => s.video = !s.video,
            TvButton::ChUp | TvButton::ChDown => {
                // ビデオ入力から押したときは、前に見ていたチャンネルに戻る
                if !std::mem::take(&mut s.video) {
                    let step = if b == TvButton::ChUp { 0 } else { CHANNELS - 2 };
                    s.channel = (s.channel + step) % CHANNELS + 1;
                }
            }
            TvButton::VolUp => (s.volume, s.mute) = ((s.volume + 1).min(LEVEL_MAX), false),
            TvButton::VolDown => (s.volume, s.mute) = (s.volume.saturating_sub(1), false),
            TvButton::Mute => s.mute = !s.mute,
            TvButton::BrightUp => s.brightness = (s.brightness + 1).min(LEVEL_MAX),
            TvButton::BrightDown => s.brightness = s.brightness.saturating_sub(1),
            TvButton::Menu if menu => return self.osd = None,
            TvButton::Menu => {
                self.row = Row::Scan;
                return self.show_menu();
            }
            TvButton::Power => {}
        }
        let s = self.status;
        let text = match b {
            TvButton::Input | TvButton::ChUp | TvButton::ChDown => self.source(),
            TvButton::BrightUp | TvButton::BrightDown => format!("{} {:2}", caption("ｱｶﾙｻ", "明るさ", "BRIGHT"), s.brightness),
            _ if s.mute => caption("ｼｮｳｵﾝ", "消音", "MUTE").to_owned(),
            _ => format!("{} {:2}", caption("ｵﾝﾘｮｳ", "音量", "VOL"), s.volume),
        };
        self.osd = Some((text, 150));
    }

    /// 画面表示の字が変わったら、開いているメニューを書き直す
    pub fn reword(&mut self) {
        if self.status.menu {
            self.show_menu();
        }
    }

    /// メニューを開いて、今の値を書く。`>` の行が、選んでいる項目
    fn show_menu(&mut self) {
        self.status.menu = true;
        let scan = self.status.overscan;
        let name = if scan < 0 { caption("ｱﾝﾀﾞｰｽｷｬﾝ", "アンダースキャン", "UNDERSCAN") } else { caption("ｵｰﾊﾞｰｽｷｬﾝ", "オーバースキャン", "OVERSCAN") };
        let mark = |row| if self.row == row { '>' } else { ' ' };
        let mut text = format!("{}\n{}{name:<9} {:2}%", caption("ﾃﾚﾋﾞ ﾒﾆｭｰ", "テレビ メニュー", "TV MENU"), mark(Row::Scan), scan.unsigned_abs());
        for &row in &self.status.kind.rows()[1..] {
            text += &match row {
                Row::Fit => format!("\n{}{} {}", mark(row), caption("ｶﾞﾒﾝ", "画面", "SCREEN"), self.status.fit.name()),
                _ => format!("\n{}{} {}", mark(row), caption("YCﾌﾞﾝﾘ", "YC分離", "Y/C SEP"), self.status.yc.name()),
            };
        }
        self.osd = Some((text, MENU_FIELDS));
    }

    /// メニューが出ているあいだの、リモコンの矢印と OK と BACK
    pub fn navigate(&mut self, key: Key) {
        let s = &mut self.status;
        let dir = match key {
            Key::Left => -1,
            Key::Right => 1,
            // 標準に戻す
            Key::Enter => 0,
            Key::Back => {
                s.menu = false;
                return self.osd = None;
            }
            Key::Up | Key::Down => {
                let rows = s.kind.rows();
                let at = rows.iter().position(|r| *r == self.row).unwrap_or(0);
                self.row = rows[(at + if key == Key::Down { 1 } else { rows.len() - 1 }) % rows.len()];
                return self.show_menu();
            }
        };
        match self.row {
            Row::Scan if dir == 0 => s.overscan = TvSettings::default().overscan,
            Row::Scan => s.overscan = (s.overscan + dir).clamp(-SCAN_MAX, SCAN_MAX),
            Row::Fit => s.fit = if dir == 0 { Fit::default() } else { s.fit.step(dir) },
            Row::Yc => {
                let yc = if dir == 0 { YcMode::default() } else { self.status.yc.step(dir) };
                if yc != self.status.yc {
                    self.status.yc = yc;
                    self.rewire();
                }
            }
        }
        self.show_menu();
    }

    /// テレビが自分で重ねる文字 (右上か、メニュー)。ビデオ入力ではデッキの出力の後に描けないので、画面側で描く
    pub fn osd(&self) -> Option<&str> {
        self.osd.as_ref().map(|o| o.0.as_str())
    }

    pub fn step(&mut self) {
        self.loose = self.loose.saturating_sub(1);
        if let Some((_, left)) = &mut self.osd {
            *left -= 1;
            if *left == 0 {
                self.osd = None;
                self.status.menu = false;
            }
        }
        let want = (self.status.power && !self.status.video).then_some(self.status.channel);
        if self.air.as_ref().map(|a| a.channel) != want {
            let how = self.settings().separation();
            self.air = want.map(|channel| tune(channel, how));
        }
    }

    /// 受信した映像と音声。ビデオ入力なら None
    pub fn receive(&mut self, sound: &mut [f32]) -> Option<&RgbaFrame> {
        let air = self.air.as_mut()?;
        sound.fill(0.0);
        match &mut air.reel {
            Some(reel) => {
                let track = (air.start + air.pipeline.field_index() as i64) % reel.recorded_tracks();
                let lines: Vec<_> = (0..HEIGHT).map(|line| Some(LineSource { track, line })).collect();
                reel.compose(&lines, &mut self.frame);
                reel.audio(sample_at(track as f64), sound);
            }
            None => self.frame.data.fill(0),
        }
        air.audio.process(sound);
        if air.reel.is_none() {
            // 局がないときの FM 検波の雑音は、そのままでは大きすぎる
            sound.iter_mut().for_each(|v| *v = (*v * 0.35).clamp(-0.4, 0.4));
        }
        Some(air.pipeline.process_field(&self.frame))
    }
}

fn tune(channel: u8, how: YcSeparation) -> Air {
    let station = STATIONS.iter().find(|s| s.0 == channel);
    let mut p = Params { seed: channel as u64 * 7717, ..Params::default() };
    p.tape.enabled = false;
    separate(how, &mut p);
    p.audio.mode = AudioMode::Linear;
    p.audio.hiss_db = -90.0;
    p.audio.wow_pct = 0.0;
    p.audio.flutter_pct = 0.0;
    p.audio.dropout_rate = 0.0;
    let (level, snow, ghost) = station.map_or((-58.0, 3.0, 0.0), |s| (s.2, s.3, s.4));
    p.rf = RfParams {
        enabled: true,
        placement: RfPlacement::AfterTape,
        snow_ire: snow,
        ghost_delay_us: 1.4,
        ghost_gain: ghost,
        agc_enabled: true,
        signal_db: level,
        flutter_db: if station.is_some() { 1.5 } else { 0.0 },
        flutter_hz: 0.6,
        sound_beat: 0.05,
        ..RfParams::default()
    };
    let audio = AudioProcessor::new(&p.audio, &p.audio_env(), 48_000);
    let reel = station.and_then(|s| programs::by_name(s.1)).map(Reel::program);
    // 放送は、見ていないあいだも時刻どおりに進んでいる
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let start = reel.as_ref().map_or(0, |r| (now * FIELD_RATE) as i64 % r.recorded_tracks());
    Air { channel, pipeline: Pipeline::new(p), audio, reel, start }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulling_the_cable_cuts_the_signal() {
        let mut tv = Tv::new(TvSettings::default());
        assert!(tv.signal());
        tv.plug(None);
        (0..CHATTER_FIELDS).for_each(|_| tv.step());
        assert!(!tv.signal());
        tv.plug(Some(Cable::SVideo));
        (0..CHATTER_FIELDS).for_each(|_| tv.step());
        assert!(tv.signal());
        assert_eq!(tv.osd(), None, "テレビが切れていれば何も出ない");
        tv.press(TvButton::Power);
        tv.plug(Some(Cable::Composite));
        assert_eq!(tv.osd(), Some("VIDEO 1"));
    }

    #[test]
    fn input_goes_around() {
        let mut tv = Tv::new(TvSettings::default());
        tv.press(TvButton::Power);
        let mut go = |b| {
            tv.press(b);
            (tv.status.video, tv.osd().unwrap().to_owned())
        };
        assert_eq!(go(TvButton::Input), (false, "1".into()));
        assert_eq!(go(TvButton::Input), (true, "VIDEO 1".into()));
        assert_eq!(go(TvButton::ChUp), (false, "1".into()), "前に見ていたチャンネルに戻る");
    }

    #[test]
    fn turning_on_shows_the_source() {
        let mut tv = Tv::new(TvSettings::default());
        tv.press(TvButton::Power);
        assert_eq!(tv.osd(), Some("VIDEO 1"));
        tv.press(TvButton::ChUp);
        tv.press(TvButton::Power);
        assert_eq!(tv.osd(), None);
        tv.press(TvButton::Power);
        assert_eq!(tv.osd(), Some("1"));
    }

    #[test]
    fn brightness_stays_in_range() {
        let mut tv = Tv::new(TvSettings::default());
        tv.press(TvButton::BrightUp);
        assert_eq!(tv.status.brightness, 15, "電源が切れていれば何も起きない");
        tv.press(TvButton::Power);
        tv.press(TvButton::Mute);
        (0..40).for_each(|_| tv.press(TvButton::BrightUp));
        assert_eq!((tv.status.brightness, tv.osd()), (30, Some("BRIGHT 30")));
        (0..40).for_each(|_| tv.press(TvButton::BrightDown));
        assert_eq!((tv.status.brightness, tv.osd()), (0, Some("BRIGHT  0")));
    }

    #[test]
    fn the_scan_goes_both_ways() {
        let mut tv = Tv::new(TvSettings { overscan: 100, ..TvSettings::default() });
        assert_eq!(tv.status.overscan, 12);
        tv.press(TvButton::Power);
        tv.press(TvButton::Menu);
        (0..15).for_each(|_| tv.navigate(Key::Left));
        assert_eq!((tv.settings().overscan, tv.osd()), (-3, Some("TV MENU\n>UNDERSCAN  3%")));
        (0..40).for_each(|_| tv.navigate(Key::Left));
        assert_eq!(tv.status.overscan, -12);
        tv.navigate(Key::Enter);
        assert_eq!((tv.status.overscan, tv.status.menu), (5, true), "OK で標準に戻る");
        tv.press(TvButton::VolUp);
        assert_eq!((tv.status.menu, tv.osd()), (false, Some("VOL 15")));
        tv.press(TvButton::Menu);
        tv.press(TvButton::Menu);
        assert_eq!((tv.status.menu, tv.osd()), (false, None));
        tv.press(TvButton::Menu);
        (0..MENU_FIELDS).for_each(|_| tv.step());
        assert!(!tv.status.menu && tv.osd().is_none(), "放っておくと閉じる");
    }

    #[test]
    fn swapping_keeps_the_input() {
        let mut tv = Tv::new(TvSettings::default());
        tv.swap(TvKind::Lcd);
        assert_eq!((tv.settings().kind, tv.osd()), (TvKind::Lcd, None), "電源が切れていれば何も出ない");
        tv.press(TvButton::Power);
        tv.press(TvButton::ChUp);
        tv.press(TvButton::Menu);
        tv.swap(TvKind::Crt);
        let s = tv.status;
        assert_eq!((s.kind, s.power, s.video, s.channel, s.menu), (TvKind::Crt, true, false, 1, false));
        assert_eq!(tv.osd(), Some("1"));
    }

    #[test]
    fn the_lcd_separates_the_color_in_three_dimensions() {
        let mut tv = Tv::new(TvSettings::default());
        let how = |tv: &Tv| tv.air.as_ref().unwrap().pipeline.params().decoder.yc_separation;
        tv.press(TvButton::Power);
        tv.press(TvButton::ChUp);
        tv.step();
        assert_eq!(how(&tv), YcSeparation::Notch);
        tv.swap(TvKind::Lcd);
        assert_eq!(how(&tv), YcSeparation::Comb3d, "放送を見たまま取り替えても効く");
        tv.press(TvButton::ChUp);
        tv.step();
        assert_eq!(how(&tv), YcSeparation::Comb3d);
    }

    #[test]
    fn the_menu_picks_the_separation_on_the_lcd() {
        let mut tv = Tv::new(TvSettings { kind: TvKind::Lcd, ..TvSettings::default() });
        tv.press(TvButton::Power);
        tv.press(TvButton::ChUp);
        tv.step();
        tv.press(TvButton::Menu);
        assert_eq!(tv.osd(), Some("TV MENU\n>OVERSCAN   5%\n Y/C SEP 3D"));
        tv.navigate(Key::Down);
        let mut go = |key| {
            tv.navigate(key);
            assert_eq!(tv.air.as_ref().unwrap().pipeline.params().decoder.yc_separation, tv.settings().separation(), "放送を見たまま効く");
            tv.settings().separation()
        };
        assert_eq!(go(Key::Right), YcSeparation::Comb3d);
        assert_eq!(go(Key::Left), YcSeparation::Adaptive2d);
        assert_eq!(go(Key::Left), YcSeparation::Notch);
        assert_eq!(go(Key::Left), YcSeparation::Notch);
        assert_eq!(tv.osd(), Some("TV MENU\n OVERSCAN   5%\n>Y/C SEP 1D"));
        assert_eq!(tv.settings().overscan, 5);
        tv.swap(TvKind::Crt);
        tv.press(TvButton::Menu);
        tv.navigate(Key::Down);
        assert_eq!(tv.osd(), Some("TV MENU\n>OVERSCAN   5%"), "ブラウン管では選べない");
        tv.swap(TvKind::Lcd);
        assert_eq!(tv.settings().yc, YcMode::One, "取り替えても覚えている");
        tv.press(TvButton::Menu);
        tv.navigate(Key::Up);
        tv.navigate(Key::Enter);
        assert_eq!(tv.settings().yc, YcMode::Three, "OK で標準に戻る");
    }

    #[test]
    fn the_wide_lcd_picks_how_to_fit_the_picture() {
        let mut tv = Tv::new(TvSettings { kind: TvKind::Wide, ..TvSettings::default() });
        assert_eq!(tv.settings().separation(), YcSeparation::Comb3d);
        tv.press(TvButton::Power);
        tv.press(TvButton::Menu);
        tv.navigate(Key::Up);
        assert_eq!(tv.osd(), Some("TV MENU\n OVERSCAN   5%\n Y/C SEP 3D\n>SCREEN NORMAL"));
        let mut go = |key| {
            tv.navigate(key);
            tv.settings().fit
        };
        assert_eq!([Key::Left, Key::Right, Key::Right, Key::Right].map(&mut go), [Fit::Normal, Fit::Zoom, Fit::Full, Fit::Full]);
        assert_eq!(go(Key::Enter), Fit::Normal, "OK で標準に戻る");
        tv.navigate(Key::Down);
        assert_eq!(tv.osd(), Some("TV MENU\n>OVERSCAN   5%\n Y/C SEP 3D\n SCREEN NORMAL"));
        assert_eq!(serde_json::to_string(&TvKind::Wide).unwrap(), "\"wide\"");
    }

    #[test]
    fn channels_wrap_around() {
        let mut tv = Tv::new(TvSettings::default());
        tv.press(TvButton::ChUp);
        assert!(tv.status.video, "電源が切れていれば何も起きない");
        tv.press(TvButton::Power);
        tv.press(TvButton::ChDown);
        assert_eq!((tv.status.video, tv.status.channel), (false, 1));
        tv.press(TvButton::ChDown);
        assert_eq!(tv.status.channel, 12);
        tv.press(TvButton::ChUp);
        assert_eq!(tv.status.channel, 1);
        tv.press(TvButton::ChUp);
        assert_eq!(tv.status.channel, 2);
    }
}
