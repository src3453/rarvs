//! コンポジット信号の符号化・受信・OSD の設定。
//!
//! `rarvs-ntsc` の `Params` がこれらの型を埋め込み、JSON 表現は型の所有者が変わっても同じ。

use serde::{Deserialize, Serialize};

pub use rarvs_core::config::Setup;

/// 送出側の個別信号要素 (ジッタ・レベル減衰・雑音)。減衰は 0..100 [%]。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SignalElementParams {
    /// 時間・位相の揺らぎ (信号要素ごとに単位が異なる)
    pub jitter: f32,
    /// 信号振幅の減衰 [%]
    pub attenuation_pct: f32,
    /// 加算雑音の rms [IRE]
    pub noise_ire: f32,
}

/// コンポジット信号内の同期・色信号ごとの劣化。
///
/// 信号は垂直帰線区間を含む全ラスタで作る。垂直同期の減衰・雑音は幅広パルス (垂直同期) そのものに掛かり、
/// 受像機の垂直同期分離 (積分回路) が同期を取り損ねると、垂直発振器が自走して画面が流れる。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SignalParams {
    /// 垂直同期: ジッタ (同期に対する映像の上下ずれ) [ライン]、幅広パルスの振幅減衰、幅広パルスの雑音
    pub vertical_sync: SignalElementParams,
    /// 水平同期: ジッタ [サンプル]、パルス振幅減衰 (等化パルスも)、雑音
    pub horizontal_sync: SignalElementParams,
    /// カラーバースト: 位相ジッタ [度]、バースト振幅減衰、雑音
    pub color_burst: SignalElementParams,
    /// 色副搬送波 (有効映像中): 位相ジッタ [度]、色信号減衰、雑音
    pub chroma_subcarrier: SignalElementParams,
}

/// 垂直帰線区間 (VBI) に重畳する信号 (送出側)。画面の外にあるが、受像機の垂直同期が外れて画面が流れたとき、
/// 画面の上下位置をずらしたとき、くし形フィルタやドロップアウト補償が隣のラインを使うときに見えてくる。
/// テープにもそのまま記録される (ただし帯域の狭い VHS ではテレテキストは潰れる)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VbiParams {
    pub enabled: bool,
    /// クローズドキャプション (EIA-608、ライン 21 / 284)。NTSC のみ
    pub closed_caption: bool,
    /// 字幕として送る文 (改行か `\n` の 2 文字で行を分ける)。`*斜体*` `_下線_` `{red}` などで属性を変えられる
    pub caption_text: String,
    /// 字幕の送り方 (ポップオン・ロールアップ・ペイントオン)
    pub caption_mode: rarvs_cc::CaptionMode,
    /// 字幕を送るチャンネル (1〜4 = CC1〜CC4。CC3/CC4 はライン 284)
    pub caption_channel: u8,
    /// VITC (垂直間隔タイムコード、SMPTE 12M)。NTSC ライン 14/16、PAL ライン 19/21
    pub vitc: bool,
    /// VITC で送る値 (None なら送出の通し番号から作る)。動画の再生位置に合わせるときに使う
    #[serde(skip)]
    pub timecode: Option<crate::vbi::Timecode>,
    /// VITS (挿入試験信号: 白バー・2T パルス・変調階段波・マルチバースト)
    pub vits: bool,
    /// 文字多重 (PAL: WST テレテキスト、NTSC: [`TeletextSystem`])
    pub teletext: bool,
    /// NTSC の文字多重の方式 (PAL は常に WST)
    pub teletext_system: TeletextSystem,
    /// 文字多重に使うライン数 (フィールドあたり)
    pub teletext_lines: u32,
    /// JTES で送る番組の番号 (マガジン 1、0〜999)。最初のライン対で送出第1モードで送る
    pub jtes_program: u16,
    /// JTES のヘッダ文 (各ページの上端の 1 行。番組・ページ番号を後ろに付ける)
    pub jtes_header: String,
    /// JTES のページの本文 (簡易マークアップ)。`---` だけの行でページを分ける (1 ページ目から順に番号を振る)
    pub jtes_pages: String,
    /// JTES のページをスーパー (ラスタ透明) で送る
    pub jtes_superimpose: bool,
    /// 画面サイズ・複製制御の識別信号 (PAL: WSS ライン 23、NTSC: IEC 61880 ライン 20)
    pub wss: bool,
}

impl Default for VbiParams {
    fn default() -> Self {
        Self {
            enabled: true,
            closed_caption: true,
            caption_text: r"RARVS CLOSED CAPTION TEST\nTHE QUICK BROWN FOX\nJUMPS OVER THE LAZY DOG".into(),
            caption_mode: rarvs_cc::CaptionMode::PopOn,
            caption_channel: 1,
            vitc: false,
            timecode: None,
            vits: true,
            teletext: false,
            teletext_system: TeletextSystem::Nabts,
            teletext_lines: 8,
            jtes_program: 100,
            jtes_header: "{cyan}RARVS 文字放送".into(),
            jtes_pages: DEFAULT_JTES_PAGES.into(),
            jtes_superimpose: false,
            wss: false,
        }
    }
}

/// JTES の既定のページ
pub const DEFAULT_JTES_PAGES: &str = "{yellow}{double}文字放送
{white}{normal}これは試験放送です。
{green}ＢＴ.６５３ Ｄ方式
{white}２９６ビットのデータラインで
送っています。
{cyan}つぎのページへ →
---
{bg:red}{white} 天気予報 {bg:none}

{white}東京　{yellow}晴れ{white}のち{dim-white}くもり
{white}大阪　{cyan}雨
{white}札幌　{white}雪

{flash}{red}大雨注意報{/flash}
---
{magenta}{wide}ニュース{normal}

{white}ビデオテープの{yellow}VHS{white}は
１９７６年に発売されました。";

/// NTSC の文字多重の方式
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TeletextSystem {
    /// NABTS (北米、10〜20 H / 273〜283 H の空きライン。内容は擬似乱数)
    #[default]
    Nabts,
    /// 日本の文字多重放送 (JTES / BT.653 System D)。14〜16・21 H / 277〜279・284 H のうち空いているライン
    Jtes,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EncoderParams {
    /// コンポジット信号 (NTSC / PAL) に変換して、受像機で復調する。
    /// オフにすると映像はデジタルのまま (カメラ・OSD・DV・キャプチャだけを通す)。
    /// アナログのテープ・RF・TBC・受像機は飛ばす。DV なら FireWire で取り込んだのと同じ経路になる
    pub enabled: bool,
    /// 輝度帯域 [MHz]
    pub luma_bw_mhz: f32,
    /// I 信号帯域 [MHz]
    pub i_bw_mhz: f32,
    /// Q 信号帯域 [MHz]
    pub q_bw_mhz: f32,
    /// PAL の U/V 信号帯域 [MHz]
    pub uv_bw_mhz: f32,
    /// 色信号の振幅倍率
    pub chroma_gain: f32,
    /// カラーバーストの振幅 [%] (100 = 規格: NTSC 40 IRE p-p、PAL 300 mV p-p)。
    /// 受像機の ACC はバーストで色の濃さを正規化するので、大きくすると ACC ありで色が薄く、小さくすると濃くなる。
    /// CGA などのコンピュータは色信号と同じ回路でバーストを作るので、規格より大きいことがある
    pub burst_level_pct: f32,
    /// 送り側の黒レベル (セットアップ)。白は 100 IRE のままで、黒〜白の振幅 (と色信号の振幅) が変わる
    pub setup: Setup,
    /// 番組を作ったモニタの基準白 (視聴者が順応している白)。受像機の `white_point` と違うと色かぶりになる
    pub white_point: WhitePoint,
    /// 送り側のガンマ補正 (逆特性) が想定する受像機のガンマ γ。RGB に 1/γ 乗を掛けてから符号化する。
    /// 入力画像は sRGB (≒ 2.2 乗) とみなすので、2.2 なら何もしない。撮像管カメラはカメラ側の `camera_gamma` を使う
    pub gamma: f32,
}

impl Default for EncoderParams {
    fn default() -> Self {
        Self {
            enabled: true,
            luma_bw_mhz: 4.2,
            i_bw_mhz: 1.3,
            q_bw_mhz: 0.6,
            uv_bw_mhz: 1.3,
            chroma_gain: 1.0,
            burst_level_pct: 100.0,
            setup: Setup::Auto,
            white_point: WhitePoint::D65,
            gamma: 2.2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum YcSeparation {
    /// トラップ (ノッチ) フィルタ。ドットクロールとクロスカラーが出る
    #[default]
    Notch,
    /// ラインくし形フィルタ (NTSC は 1H、PAL は 2H)
    Comb,
    /// 適応くし形 (上下 2 ラインと比べる 3 ライン構成)。画素ごとに横の相関を調べて
    /// 垂直 BPF (ラインくし形) と水平×垂直 BPF を切り替える。
    /// 横に色が変わる縦縞の境目のドットは消えるが、縦に色が変わる境目 (横縞) のドットは残る
    #[serde(rename = "comb_adaptive")]
    CombAdaptive,
    /// 2 次元適応型 Y/C 分離 (3 ライン構成)。画素ごとに縦・横の相関を調べて
    /// 水平 BPF・垂直 BPF (ラインくし形)・水平×垂直 BPF を切り替える。
    /// 縦の色の境目 (ラインくし形のドット) も横の色の境目 (水平 BPF のドット) も抑える
    #[serde(rename = "adaptive2d")]
    Adaptive2d,
    /// 3 次元 (フレームくし形) Y/C 分離。画面バッファに持った前のフレーム
    /// (副搬送波が 180° ずれた NTSC 1 フレーム / PAL 2 フレーム前) と比べて分離する。
    /// 動きのある部分はラインくし形に切り替える (動き適応)
    #[serde(rename = "comb3d")]
    Comb3d,
}

/// 3 次元 Y/C 分離で動きを検出した部分に使う 2 次元の分離方式
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum MotionFallback {
    /// ラインくし形 (くし形 + 水平バンドパス)。縦縞の境目にもドットが出る
    #[default]
    #[serde(rename = "comb")]
    Comb,
    /// 適応くし形。縦縞の境目のドットは消えるが、横縞の境目のドットは残る
    #[serde(rename = "comb_adaptive")]
    CombAdaptive,
    /// 2 次元適応型 (水平・垂直・水平×垂直 BPF の切り替え)
    #[serde(rename = "adaptive2d")]
    Adaptive2d,
}

/// 基準白 (色温度)。SMPTE 170M は D65、日本の NTSC は 9300 K + 27 MPCD
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum WhitePoint {
    #[default]
    #[serde(rename = "d65")]
    D65,
    /// 9300 K + 27 MPCD
    #[serde(rename = "d93")]
    D93,
}

/// NTSC 受像機の色復調方式 (どの軸で同期検波し、どう色差 3 つに組み直すか)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChromaDemod {
    /// I/Q 軸で検波し、両方を `chroma_bw_mhz` の帯域で通す (理想化した復調)
    #[default]
    Iq,
    /// 本来の I/Q 復調: I は `chroma_bw_mhz` (約 1.3 MHz)、Q は `narrow_bw_mhz` (約 0.5 MHz) で通し、
    /// 遅れの小さい I を遅延線で Q に揃える。送られてきた色を全部使う
    IqWide,
    /// R-Y・B-Y の 2 軸で検波 (±`narrow_bw_mhz`)。G-Y は
    /// G-Y = −0.51(R-Y) − 0.19(B-Y) のマトリクスで作る。IC 化以降の大半の受像機
    RyBy,
    /// X・Z の 2 軸で検波し (±`narrow_bw_mhz`)、カソードを共通にした 3 本の色差増幅管で
    /// R-Y・G-Y・B-Y を作る真空管時代の方式。G-Y 管はカソード電圧だけで動くので、
    /// 増幅率がそろっている限り色差のどれかに色相・振幅の誤差が残る
    Xz,
}

/// 発振器 1 つぶんの周波数の誤差と揺れ。すべて公称周波数に対する比 [ppm] で指定する
/// (1 ppm = 色副搬送波 NTSC で約 3.58 Hz、水平 15.734 kHz で約 0.016 Hz)。
///
/// 瞬時の周波数誤差 = `offset_ppm` + ドリフト + ワウ + フラッタ。これを積分した位相のずれに、
/// ラインごとに独立な時間ジッタ (`jitter_ns`) が加わる。PLL・AFC で同期している発振器では
/// 周波数誤差はループの追従が有限なぶんだけ定常位相誤差として残り、ジッタは出力にそのまま乗る
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClockParams {
    /// 自走周波数のずれ (水晶・セラミック振動子の個体差・調整ずれ) [ppm]
    pub offset_ppm: f32,
    /// ドリフト (温度などによるゆっくりした不規則な変化) の rms [ppm]
    pub drift_ppm: f32,
    /// ドリフトの相関時間 [s] (これより長い時間で別の値へ移っていく)
    pub drift_time_s: f32,
    /// ワウ (遅い周期的な周波数の揺れ) の振幅 [ppm]
    pub wow_ppm: f32,
    /// ワウの周波数 [Hz]
    pub wow_hz: f32,
    /// フラッタ (速い周期的な周波数の揺れ。電源リプル・振動など) の振幅 [ppm]
    pub flutter_ppm: f32,
    /// フラッタの周波数 [Hz]
    pub flutter_hz: f32,
    /// ジッタ (ラインごとに独立な時間の揺れ) の rms [ns]
    pub jitter_ns: f32,
}

impl Default for ClockParams {
    fn default() -> Self {
        Self {
            offset_ppm: 0.0,
            drift_ppm: 0.0,
            drift_time_s: 20.0,
            wow_ppm: 0.0,
            wow_hz: 0.5,
            flutter_ppm: 0.0,
            flutter_hz: 12.0,
            jitter_ns: 0.0,
        }
    }
}

impl ClockParams {
    /// 誤差も揺れもない理想的な発振器か
    pub fn is_ideal(&self) -> bool {
        self.offset_ppm == 0.0
            && self.drift_ppm == 0.0
            && self.wow_ppm == 0.0
            && self.flutter_ppm == 0.0
            && self.jitter_ns == 0.0
    }
}

/// 受像機の発振器
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReceiverClocks {
    /// 色副搬送波発振器 (水晶 VCXO)。バーストに PLL で同期する。追従が有限 (`burst_pll` < 1) だと
    /// 周波数のずれが定常位相誤差 ≒ 2π·Δf·T_H·(1 − k)/k として残り、NTSC では色相ずれ、PAL では彩度低下になる。
    /// バーストのないライン (垂直帰線区間・カラーキラー域) では位相がずれの速さで流れる
    pub chroma: ClockParams,
    /// 水平発振器 (AFC で水平同期に同期する)。ずれは画面の横位置のずれ、揺れは横揺れ・ラインごとのぎざぎざになる。
    /// ずれが AFC の引き込み範囲を超えると同期が外れ、画面が斜めに裂ける
    pub horizontal: ClockParams,
    /// 垂直発振器 (`v_hold_pct` の自走周期にさらに掛かる)。同期の窓の中にあるあいだは効かず、
    /// 窓を外れると画面が上下に流れる
    pub vertical: ClockParams,
}

impl Default for ReceiverClocks {
    fn default() -> Self {
        Self {
            // NTSC の色副搬送波で約 50 Hz
            chroma: ClockParams { offset_ppm: 14.0, ..Default::default() },
            horizontal: ClockParams::default(),
            vertical: ClockParams::default(),
        }
    }
}

/// 受像機 (NTSC / PAL デコーダ)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DecoderParams {
    pub yc_separation: YcSeparation,
    /// 3 次元 Y/C 分離の動き検出のしきい値 [IRE]。フレーム間差 (色副搬送波を除いたもの) がこれを超えると
    /// ラインくし形へ移り始め、2 倍で完全に切り替わる。大きいほど動きに鈍く、動く部分にクロスカラーの残像が出る
    pub motion_threshold_ire: f32,
    /// 3 次元 Y/C 分離の動き適応 (動き検出でラインくし形へ切り替える)。切ると常にフレームくし形になり、
    /// 動く部分の輪郭に前のフレームの絵が色の縞・二重像として残る
    pub motion_adaptive: bool,
    /// 3 次元 Y/C 分離で動きを検出した部分 (と、画面バッファがたまる前) に使う 2 次元の分離方式
    pub motion_fallback: MotionFallback,
    /// 3 次元 Y/C 分離の画面バッファ (フレームメモリ) のビット数。同期先端〜ピークを量子化する。
    /// 少ないと静止部分でもフレーム間差に量子化誤差が出て、色と輝度に細かい雑音・等高線が乗る。0 で量子化しない
    pub frame_buffer_bits: u32,
    /// 復調後の色差帯域 [MHz]
    pub chroma_bw_mhz: f32,
    /// 輝度のハイシェルフ (画質調整の輪郭補正に相当) の利得 [dB]。正で輪郭が立ち、負で甘くなる。0 で素通し
    pub luma_shelf_db: f32,
    /// 輝度のハイシェルフのコーナー周波数 [MHz]
    pub luma_shelf_mhz: f32,
    /// 色差のハイシェルフ (復調後) の利得 [dB]。正で色の輪郭が立ち、負でさらににじむ。0 で素通し
    pub chroma_shelf_db: f32,
    /// 色差のハイシェルフのコーナー周波数 [MHz]
    pub chroma_shelf_mhz: f32,
    /// 受像機が黒とみなすレベル (セットアップ)。送り側と違うと、7.5 IRE の信号を 0 IRE の受像機で見れば
    /// 黒が浮いて白っぽく、逆なら暗部がつぶれる
    pub setup: Setup,
    /// 受像機 (ブラウン管) の白色点。RGB = 1 をどの色で光らせるか
    pub white_point: WhitePoint,
    /// 受像機 (ブラウン管) のガンマ。送り側の想定より大きいと暗部が沈んでコントラストが強く、小さいと眠い絵になる
    pub gamma: f32,
    /// NTSC の色復調方式
    pub chroma_demod: ChromaDemod,
    /// 狭帯域側 (Q・R-Y/B-Y・X/Z) の色差帯域 [MHz]。`chroma_demod` が `Iq` 以外のとき使う
    pub narrow_bw_mhz: f32,
    /// X/Z 復調: X 復調軸 [°] (B-Y 軸を 0°、R-Y 軸を 90° とした、色差増幅管で反転したあとの位相)
    pub xz_x_axis_deg: f32,
    /// X/Z 復調: X 復調出力の利得 (I/Q 検波出力に対する倍率)
    pub xz_x_gain: f32,
    /// X/Z 復調: Z 復調軸 [°]
    pub xz_z_axis_deg: f32,
    /// X/Z 復調: Z 復調出力の利得
    pub xz_z_gain: f32,
    /// X/Z 復調: 共通カソード抵抗による結合 E_K = k(E_X + E_Z)。
    /// 増幅管の相互コンダクタンス gm とカソード抵抗 Rk で k = gm·Rk / (1 + 3·gm·Rk) (0〜1/3)
    pub xz_cathode_k: f32,
    /// 自動色レベル調整 (バースト振幅で正規化)
    pub acc: bool,
    /// バーストが弱いときに色を消す
    pub color_killer: bool,
    /// カラーキラーの検出閾値 [IRE]。バースト振幅 (片側) がこれより小さいラインの色を消す。
    /// PLL・PAL アイデントがバーストを有効とみなす振幅 ([`BURST_LOCK_IRE`]) には影響しない
    pub color_killer_threshold_ire: f32,
    /// 水平 AFC の追従係数 (0 = 追従しない, 1 = 即時追従)
    pub h_pll: f32,
    /// 色副搬送波 PLL のバーストへの追従係数 (ライン単位。1 = ラインごとにバーストへ即時同期)。
    /// 小さいとテープのライン単位の位相ゆらぎを取り切れず、NTSC は色相の揺れ、PAL は彩度低下
    /// (遅延線なしならハノーバーバー) になる。実機の APC はループ帯域が数百 Hz で、0.1〜0.3 程度に当たる
    pub burst_pll: f32,
    /// 受像機の発振器 (色副搬送波 VCXO・水平発振器・垂直発振器) の周波数のずれと揺れ
    pub clocks: ReceiverClocks,
    /// PAL: 1H 遅延線で前のラインと色差を平均する (位相誤差が色相ずれではなく彩度低下になる)。
    /// 切ると「シンプル PAL」になり、位相誤差がハノーバーバー (ライン交互の色相ずれ) として見える
    pub pal_delay_line: bool,
    /// VHS HQ playback YNR: gain of the 1H-uncorrelated residual that is subtracted (0 = bypass).
    /// About 0.35 / 0.55 reach the SP / LP-EP minimum of a period IC (1.5 / 2.5 dB)
    pub ynr_strength: f32,
    /// Frame-recursive playback DNR strength (0 = bypass, 1 = recursion coefficient 7/8)
    pub dnr_strength: f32,
    /// Frame difference from which the DNR treats a sample as motion and stops correcting [IRE].
    /// The correction itself is limited to 3/8 of this
    pub dnr_motion_threshold_ire: f32,
    /// ADC/DAC resolution around the playback DNR (0 = no quantization)
    pub nr_bits: u32,
    pub contrast: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub hue_deg: f32,
    /// 垂直ホールド: 垂直発振器の自走周波数のずれ [%]。負 (自走が遅い) なら垂直同期で引き込まれる。
    /// 正や大きく負にずらすと同期を取れず、画面が上下に流れる (帰線区間の黒帯が見える)
    pub v_hold_pct: f32,
    /// 垂直同期を受け付ける範囲 (自走周期の終わりからの割合)。広いほど引き込みやすいが雑音で誤トリガしやすい
    pub v_sync_window: f32,
    /// 垂直同期分離の積分回路の時定数 [µs]
    pub v_integrator_us: f32,
    /// 画面の上下位置 [ライン]。負にすると帰線区間 (VBI のデータ・試験信号) が画面の上に見えてくる
    pub vertical_position: f32,
    /// 字幕デコーダ: ライン 21 / 284 のクローズドキャプションを解読して画面に出す (NTSC)
    pub caption_display: bool,
    /// 字幕デコーダで表示するチャンネル (1〜4 = CC1〜CC4)
    pub caption_channel: u8,
    /// 文字放送受信機 (JTES): 14〜16・21 H / 277〜279・284 H を読み、選んだ番組・ページを画面に出す (NTSC)
    pub teletext_display: bool,
    /// 文字放送受信機で選ぶ番組番号 (マガジン 1、0〜999)
    pub teletext_program: u16,
    /// 文字放送受信機で選ぶページ番号 (1〜99)
    pub teletext_page: u8,
    /// 文字放送受信機: コンシールで隠した部分を表示する
    pub teletext_reveal: bool,
}

/// 色副搬送波 PLL と PAL アイデントがバーストを有効とみなす最小の振幅 [IRE]
pub(crate) const BURST_LOCK_IRE: f32 = 3.0;

impl Default for DecoderParams {
    fn default() -> Self {
        Self {
            yc_separation: YcSeparation::Notch,
            motion_threshold_ire: 3.0,
            motion_adaptive: true,
            motion_fallback: MotionFallback::Comb,
            frame_buffer_bits: 8,
            chroma_bw_mhz: 1.3,
            luma_shelf_db: 0.0,
            luma_shelf_mhz: 2.0,
            chroma_shelf_db: 0.0,
            chroma_shelf_mhz: 0.5,
            setup: Setup::Auto,
            white_point: WhitePoint::D65,
            gamma: 2.2,
            chroma_demod: ChromaDemod::Iq,
            narrow_bw_mhz: 0.5,
            // 増幅率がそろった 3 管で R-Y・G-Y・B-Y の誤差が最小になるよう合わせた値。
            // R-Y・B-Y はほぼ正しく、G-Y が約 −23° ずれる
            xz_x_axis_deg: 72.1,
            xz_x_gain: 1.637,
            xz_z_axis_deg: 9.4,
            xz_z_gain: 2.569,
            xz_cathode_k: 0.18,
            acc: true,
            color_killer: true,
            color_killer_threshold_ire: BURST_LOCK_IRE,
            h_pll: 0.25,
            burst_pll: 0.7,
            clocks: ReceiverClocks::default(),
            pal_delay_line: true,
            ynr_strength: 0.0,
            dnr_strength: 0.0,
            dnr_motion_threshold_ire: 5.5,
            nr_bits: 8,
            contrast: 1.0,
            brightness: 0.0,
            saturation: 1.0,
            hue_deg: 0.0,
            v_hold_pct: -4.0,
            v_sync_window: 0.2,
            v_integrator_us: 30.0,
            vertical_position: 0.0,
            caption_display: false,
            caption_channel: 1,
            teletext_display: false,
            teletext_program: 100,
            teletext_page: 1,
            teletext_reveal: false,
        }
    }
}

/// ダイレクト接続 (HDMI) の色差の標本化
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChromaSampling {
    /// 4:4:4 (色差も画素ごと)
    #[serde(rename = "444")]
    Yuv444,
    /// 4:2:2 (色差は水平に 2 画素で 1 つ)
    #[default]
    #[serde(rename = "422")]
    Yuv422,
}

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

/// OSD (オンスクリーン表示)。書式は `osd::markup` を参照。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OsdParams {
    pub enabled: bool,
    pub mode: OsdMode,
    /// 表示内容のマークアップ
    pub markup: String,
    /// 既定の文字サイズ (1 = 2×2 ドット/画素, 1〜8)
    pub scale: u32,
    /// 不透明度 (0..1)
    pub opacity: f32,
    /// `{date}` `{time}` などの起点となる日時 ("YYYY-MM-DD HH:MM:SS")
    pub start_datetime: String,
    /// フォントファイル (.ttf / .otf / .ttc) のパス。空なら内蔵のドットフォント
    pub font: String,
    /// .ttc 内のフォント番号
    pub font_index: u32,
    /// 外部フォントを 1 em あたり何ドットで表示するか (0 = なめらかに描く)
    pub font_dots: u32,
    /// ドット表示の角の補間 (以前の `font_rounding: true / false` も読める)
    #[serde(alias = "font_rounding", deserialize_with = "smoothing_or_bool")]
    pub smoothing: OsdSmoothing,
    /// 角の補間の倍率 (使える値は方式ごとに違う。[`crate::osd::smooth`])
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

/// OSD の要素 1 つ。色は [`crate::osd::markup::parse_color`] の書き方で、空か "none" なら描かない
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
    /// フォントファイルのパス。空なら内蔵のドットフォント、"5x7" なら内蔵の 5×7 ドット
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
