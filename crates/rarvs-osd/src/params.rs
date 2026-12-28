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
    /// 要素 (後ろにあるものほど手前に描く)
    pub elements: Vec<OsdElement>,
    /// 要素から使うドット絵
    pub graphics: Vec<OsdGraphic>,
    /// テープ残量・バッテリーのシミュレーション
    pub sim: OsdSim,
}

impl OsdParams {
    /// 音声のレベルメーターを表示しているか
    pub fn shows_audio(&self) -> bool {
        let audio = |c: &OsdContent| matches!(c, OsdContent::Meter(m) if m.source == OsdMeterSource::Audio);
        self.enabled && self.elements.iter().any(|e| e.enabled && audio(&e.content))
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
            graphics: Vec::new(),
            sim: OsdSim::default(),
        }
    }
}
