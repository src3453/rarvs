//! OSD の設定。JSON の形は、アプリの OSD エディタとプリセットが使う。

use serde::{Deserialize, Serialize};

/// OSD の合成先
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdMode {
    /// アナログ映像処理を通さず、最終画面に直接重ねる
    Direct,
    /// キャプチャ処理の直前に重ねる
    Capture,
    /// テープ再生後のコンポジット信号にデッキが重畳する
    #[default]
    Composite,
    /// 録画時にテープへ焼き込まれている (カメラの日付表示など)
    Tape,
}

/// OSD (オンスクリーン表示)。書式は [`crate::markup`] を参照。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdParams {
    pub enabled: bool,
    pub mode: OsdMode,
    /// 表示内容のマークアップ
    pub markup: String,
    /// 既定の文字サイズ (1 = 2×2 ドット/画素, 1〜8)
    pub scale: u32,
    /// 文字の横・縦の倍率 (2 で倍角)
    pub width: f32,
    pub height: f32,
    /// 字間・行間に足す量 [内蔵のドットフォントのドット]
    pub letter_spacing: f32,
    pub line_spacing: f32,
    /// 不透明度 (0..1)
    pub opacity: f32,
    /// `{date}` `{time}` などの起点となる日時 ("YYYY-MM-DD HH:MM:SS")
    pub start_datetime: String,
    /// フォントファイル (.ttf / .otf / .ttc) のパスか、内蔵の書体の名前 ([`crate::face::open`])
    pub font: String,
    /// .ttc 内のフォント番号
    pub font_index: u32,
    /// 外部フォントを 1 em あたり何ドットで表示するか (0 = なめらかに描く)
    pub font_dots: u32,
    /// ドット表示の角の補間 (以前の `font_rounding: true / false` も読める)
    #[serde(alias = "font_rounding", deserialize_with = "smoothing_or_bool")]
    pub smoothing: OsdSmoothing,
    /// 角の補間の倍率 (使える値は方式ごとに違う。[`crate::smooth`])
    pub smoothing_scale: u32,
    /// いつも出す要素 (後ろにあるものほど手前に描く)
    pub elements: Vec<OsdElement>,
    /// 条件で出し入れするページ。`elements` より手前に、並び順に重ねる ([`crate::director`])
    pub pages: Vec<OsdPage>,
    /// ページを切り替える Lua のスクリプト ([`crate::script`])。空なら使わない
    pub script: String,
    /// `{date}` `{time}` などが示す時刻
    pub clock: OsdClock,
    /// 要素から使うドット絵
    pub graphics: Vec<OsdGraphic>,
    /// テープ残量・バッテリーのシミュレーション
    pub sim: OsdSim,
}

impl OsdParams {
    /// 音声のレベルメーターを表示しているか
    pub fn shows_audio(&self) -> bool {
        let audio = |c: &OsdContent| matches!(c, OsdContent::Meter(m) if m.source == OsdMeterSource::Audio);
        let mut elements = self.elements.iter().chain(self.pages.iter().flat_map(|p| &p.elements));
        self.enabled && (elements.any(|e| e.enabled && audio(&e.content)) || self.script.contains("audio"))
    }
}

/// ドット文字・ドット絵の角の補間
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OsdSmoothing {
    None,
    /// テレテキストの文字発生器の斜め補間 (2 倍)
    #[default]
    Saa5050,
    /// Scale2x / Scale3x
    Epx,
    /// MMPX (形と色を保つ 2 倍)
    Mmpx,
    /// OmniScale (HQnx 系。曲線と斜めをアンチエイリアスする)。
    /// 廃止した xBR を使う古い設定も、これとして読む
    #[serde(rename = "omniscale", alias = "xbr")]
    OmniScale,
}

impl OsdSmoothing {
    pub const ALL: [Self; 5] = [Self::None, Self::Saa5050, Self::Epx, Self::Mmpx, Self::OmniScale];
}

fn smoothing_or_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<OsdSmoothing, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Rounding(bool),
        Kind(OsdSmoothing),
    }
    Ok(match Either::deserialize(d)? {
        Either::Rounding(true) => OsdSmoothing::Saa5050,
        Either::Rounding(false) => OsdSmoothing::None,
        Either::Kind(k) => k,
    })
}

/// 要素の基準点 (左・上 / 中央 / 右・下)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdAnchor {
    #[default]
    Start,
    Center,
    End,
}

/// 点滅する条件
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdBlinkWhen {
    #[default]
    Always,
    /// バッテリーが少なくなったら
    BatteryLow,
    /// テープが残り少なくなったら
    TapeLow,
}

/// OSD の要素 1 つ。色は [`crate::markup::parse_color`] の書き方で、空か "none" なら描かない
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdElement {
    pub name: String,
    pub enabled: bool,
    /// 重ねる段
    pub stage: OsdMode,
    /// 基準点の位置 [画面の %]
    pub x: f32,
    pub y: f32,
    pub align: OsdAnchor,
    pub valign: OsdAnchor,
    /// ドットの大きさ (1 = 1 ドットが 1.5 ライン, 1〜8)
    pub size: u32,
    /// 横・縦の倍率
    pub width: f32,
    pub height: f32,
    /// 字間・行間に足す量 [内蔵のドットフォントのドット]。縦横の倍率に従う
    pub letter_spacing: f32,
    pub line_spacing: f32,
    /// フォントファイルのパスか、内蔵の書体の名前 ([`crate::face::open`])
    pub font: String,
    pub font_index: u32,
    pub font_dots: u32,
    pub smoothing: OsdSmoothing,
    pub smoothing_scale: u32,
    pub color: String,
    pub bg: String,
    pub edge: String,
    /// 縁取りの太さ [画素]
    pub edge_width: u32,
    pub shadow: String,
    /// 影のずれ [画素]
    pub shadow_offset: u32,
    /// 背景の余白 [画素]
    pub bg_pad: u32,
    pub opacity: f32,
    /// 点滅の速さ [Hz] (0 = 点滅しない)
    pub blink_hz: f32,
    /// 点滅の 1 周期のうち表示している割合
    pub blink_duty: f32,
    pub blink_when: OsdBlinkWhen,
    /// 流す向き。流すあいだ、その向きの位置は使わない
    pub scroll: OsdScroll,
    /// 流す速さ [画面の幅か高さの % / 秒]
    pub scroll_speed: f32,
    /// 流れ終わったら、また初めから流す
    pub scroll_repeat: bool,
    pub content: OsdContent,
}

impl Default for OsdElement {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            stage: OsdMode::Composite,
            x: 10.0,
            y: 10.0,
            align: OsdAnchor::Start,
            valign: OsdAnchor::Start,
            size: 2,
            width: 1.0,
            height: 1.0,
            letter_spacing: 0.0,
            line_spacing: 0.0,
            font: String::new(),
            font_index: 0,
            font_dots: 16,
            smoothing: OsdSmoothing::Saa5050,
            smoothing_scale: 4,
            color: "#ffffff".into(),
            bg: String::new(),
            edge: "#000000".into(),
            edge_width: 2,
            shadow: String::new(),
            shadow_offset: 3,
            bg_pad: 4,
            opacity: 1.0,
            blink_hz: 0.0,
            blink_duty: 0.5,
            blink_when: OsdBlinkWhen::Always,
            scroll: OsdScroll::None,
            scroll_speed: 15.0,
            scroll_repeat: true,
            content: OsdContent::default(),
        }
    }
}

/// 要素の中身
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OsdContent {
    Text(OsdText),
    Graphic(OsdGraphicUse),
    Meter(OsdMeter),
    Box(OsdBox),
    Image(OsdImage),
}

impl Default for OsdContent {
    fn default() -> Self {
        Self::Text(OsdText::default())
    }
}

/// 文字 (マークアップのタグと置換が使える)
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdText {
    pub text: String,
}

/// 四角 (テロップの下敷きの帯など)。`color` で塗る
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdBox {
    /// 大きさ [画面の %]
    pub w: f32,
    pub h: f32,
}

impl Default for OsdBox {
    fn default() -> Self {
        Self { w: 80.0, h: 12.0 }
    }
}

/// 画像ファイル (ロゴなど)。縦横比は保つ
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdImage {
    pub path: String,
    /// 高さ [画面の %]
    pub h: f32,
}

impl Default for OsdImage {
    fn default() -> Self {
        Self { path: String::new(), h: 15.0 }
    }
}

/// 要素を流す向き
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdScroll {
    #[default]
    None,
    /// 右の端から左へ
    Left,
    /// 下の端から上へ
    Up,
}

/// 日付と時刻の元
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdClock {
    /// `start_datetime` から進める
    #[default]
    Start,
    /// いまの時刻。使う側が時刻を渡さなければ `Start` と同じ
    Wall,
}

/// デッキの動作
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OsdTransport {
    /// カセットを入れてから、テープが動き出すまで
    Loading,
    #[default]
    Play,
    Cue,
    Review,
    Still,
    Stop,
}

impl OsdTransport {
    /// スクリプトと JSON での名前
    pub fn name(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Play => "play",
            Self::Cue => "cue",
            Self::Review => "review",
            Self::Still => "still",
            Self::Stop => "stop",
        }
    }
}

/// 条件で出し入れする、要素の束
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdPage {
    /// スクリプトと、操作のボタンで指す名前
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub elements: Vec<OsdElement>,
    pub when: OsdWhen,
    /// 同じ番号のページは同時に 1 つしか出さず、並びの先にあるものを優先する (0 = ほかのページと関係なく出す)
    pub group: u32,
    /// 条件が揃ってから出すまで [秒]
    pub delay: f32,
    /// 出している長さ [秒] (0 = 条件が揃っているあいだ)
    pub hold: f32,
    pub enter: OsdTransition,
    pub leave: OsdTransition,
}

impl Default for OsdPage {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            elements: Vec::new(),
            when: OsdWhen::default(),
            group: 0,
            delay: 0.0,
            hold: 0.0,
            enter: OsdTransition::default(),
            leave: OsdTransition::default(),
        }
    }
}

/// ページを出す条件。指定したものがすべて揃ったときに出す。何も指定しなければいつも出す
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdWhen {
    /// 操作のボタンかスクリプトで出す (ほかの条件は使わない)
    pub manual: bool,
    /// このどれかの動作のとき (空 = どれでも)
    pub transport: Vec<OsdTransport>,
    /// 録画中 / 録画していないとき
    pub recording: Option<bool>,
    /// トラッキングを自動で合わせているあいだ
    pub tracking: bool,
    pub tape_low: bool,
    pub battery_low: bool,
    /// 映像の中の位置 [秒]
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// ページの出し方・消し方
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdTransition {
    pub kind: OsdTransitionKind,
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdTransitionKind {
    #[default]
    Cut,
    Fade,
    /// 要素の左から右へ現れる
    Wipe,
    /// 画面のその端から入り、その端へ出る
    Left,
    Right,
    Top,
    Bottom,
}

/// ドット絵のどのコマを出すか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdDrive {
    /// 決まったコマ
    #[default]
    Fixed,
    /// 順に切り替える
    Animate,
    /// 残量 (最初のコマが空、最後のコマが満タン)
    Battery,
    Tape,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdGraphicUse {
    /// [`OsdGraphic::id`]
    pub graphic: String,
    pub drive: OsdDrive,
    pub frame: u32,
    pub fps: f32,
}

impl Default for OsdGraphicUse {
    fn default() -> Self {
        Self { graphic: String::new(), drive: OsdDrive::Fixed, frame: 0, fps: 4.0 }
    }
}

/// メーターが示す値
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OsdMeterSource {
    /// 音声の左右のレベル (音声がなければシミュレーション)
    #[default]
    Audio,
    /// 音声らしく動くシミュレーション
    Simulated,
    Battery,
    Tape,
}

/// 棒グラフ。大きさの単位はドット ([`OsdElement::size`] で大きさが変わる)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdMeter {
    pub source: OsdMeterSource,
    /// 音声の左右を 1 本にまとめる
    pub mono: bool,
    pub vertical: bool,
    pub length: u32,
    pub thickness: u32,
    /// 左右の棒の間隔
    pub gap: u32,
    /// 区切りの数 (0 = 区切らない)
    pub segments: u32,
    /// 音声のいちばん下の目盛 [dBFS]
    pub min_db: f32,
    /// この割合より上を `color_high` で塗る
    pub high_from: f32,
    pub color_high: String,
    /// 消えている部分の色
    pub color_off: String,
    /// 音声のピークを保持して表示する
    pub peak_hold: bool,
}

impl Default for OsdMeter {
    fn default() -> Self {
        Self {
            source: OsdMeterSource::Audio,
            mono: false,
            vertical: false,
            length: 47,
            thickness: 3,
            gap: 2,
            segments: 16,
            min_db: -40.0,
            high_from: 0.8,
            color_high: "#ff4040".into(),
            color_off: "#00000080".into(),
            peak_hold: true,
        }
    }
}

/// ドット絵。1 ドットは画面上で正方形になる
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdGraphic {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// 色。"fg" / "edge" は要素の文字色・縁取りの色
    pub palette: Vec<String>,
    /// コマ → 行。1 文字 = 1 ドットで、0〜9・a〜z が `palette` の番号、それ以外は透明
    pub frames: Vec<Vec<String>>,
}

/// テープ残量・バッテリーのシミュレーション
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdSim {
    /// テープの長さ [分]
    pub tape_minutes: f32,
    /// 始めたときに使ってある分 [分]
    pub tape_used: f32,
    /// 残り少ないとみなす残量 [分]
    pub tape_low: f32,
    /// 始めたときのバッテリー残量 [%]
    pub battery_start: f32,
    /// 満充電から空になるまで [分]
    pub battery_minutes: f32,
    /// 残り少ないとみなす残量 [%]
    pub battery_low: f32,
    /// 時間の進む速さの倍率 (テープとバッテリーだけ)
    pub rate: f32,
}

impl OsdSim {
    /// 始めてから `seconds` 秒後の、テープの残り [分] とバッテリーの残り (0..1)
    pub(crate) fn left(&self, seconds: f64) -> (f32, f32) {
        let within = |v: f32, lo: f32, hi: f32, other: f32| if v.is_finite() { v.clamp(lo, hi) } else { other };
        let minutes = (seconds / 60.0) as f32 * within(self.rate, 0.0, 10_000.0, 1.0);
        let total = self.tape_total();
        let tape = (total - within(self.tape_used, 0.0, total, 0.0) - minutes).max(0.0);
        let battery = within(self.battery_start, 0.0, 100.0, 100.0) / 100.0 - minutes / within(self.battery_minutes, 0.1, 100_000.0, 90.0);
        (tape, battery.max(0.0))
    }

    /// テープの長さ [分]
    pub(crate) fn tape_total(&self) -> f32 {
        if self.tape_minutes.is_finite() { self.tape_minutes.clamp(0.1, 10_000.0) } else { 120.0 }
    }
}

impl Default for OsdSim {
    fn default() -> Self {
        Self {
            tape_minutes: 120.0,
            tape_used: 0.0,
            tape_low: 5.0,
            battery_start: 100.0,
            battery_minutes: 90.0,
            battery_low: 15.0,
            rate: 1.0,
        }
    }
}

impl Default for OsdParams {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: OsdMode::Composite,
            markup: "<pos=56,48><edge=black>PLAY ▶</edge>
<pos=56,400><edge=black>{counter}   <color=#9cf>SP</color></edge>
<pos=698,400><align=right><edge=black>{MON}.{D} {Y}</edge>".into(),
            scale: 2,
            width: 1.0,
            height: 1.0,
            letter_spacing: 0.0,
            line_spacing: 0.0,
            opacity: 1.0,
            start_datetime: "1995-08-12 14:30:00".into(),
            font: String::new(),
            font_index: 0,
            font_dots: 16,
            smoothing: OsdSmoothing::Saa5050,
            smoothing_scale: 4,
            elements: Vec::new(),
            pages: Vec::new(),
            script: String::new(),
            clock: OsdClock::Start,
            graphics: Vec::new(),
            sim: OsdSim::default(),
        }
    }
}
