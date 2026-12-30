//! シミュレーションパラメータ。GUI とは JSON (serde) でやり取りする。
//! 全フィールドに `#[serde(default)]` を付け、古いプリセットも読めるようにしている。

use serde::{Deserialize, Serialize};

pub use crate::timing::TvStandard;
pub use rarvs_composite::params::{
    CableParams, ChromaDemod, ChromaSampling, ClockParams, ColorKillerMode, DEFAULT_JTES_PAGES, DecoderParams, EncoderParams,
    OsdAnchor, OsdBlinkWhen, OsdContent, OsdDrive, OsdElement, OsdGraphic, OsdGraphicUse, OsdMeter,
    OsdMeterSource, OsdMode, OsdParams, OsdSim, OsdSmoothing, OsdText, ReceiverClocks, SignalElementParams, SignalParams, TeletextSystem,
    MotionFallback, VbiParams, WhitePoint, YcSeparation,
};
pub use rarvs_core::aspect::{AspectMode, BarColor, BarFill, BarParams, ScreenAspect, ScreenParams};
pub use rarvs_composite::vbi::TimecodeClock;
pub use rarvs_core::config::Setup;
pub use rarvs_fx::params::{
    AgcMode, AudioMode, AudioParams, CaptureCodec, CaptureLevels, CaptureParams, ChromaSubsampling, Deinterlace,
    DeinterlaceParams, RfParams, RfPlacement, TbcParams,
};
pub use rarvs_ced::CedParams;
pub use rarvs_ld::LdParams;
pub use rarvs_fm_core::FmDemod;
pub use rarvs_tape::deck::{DeckParams, DigitalStill, HeadSet, SearchServo, TapeMode, TapeSpeed};
pub use rarvs_magnetic_core::{JaSolver, MagneticMedia, MagneticModel};
pub use rarvs_vcd::{DiscParams as VcdDiscParams, VcdParams};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Params {
    /// テレビ方式 (信号のタイミング・色の符号化)
    pub standard: TvStandard,
    /// NTSC を 1 ライン 228 周期の非標準ラインにする (CGA・Apple II などのコンピュータの出力)。
    /// 画素の縞によるアーティファクトカラーがラインごとに反転しなくなる ([`crate::timing::NTSC_228`])
    pub ntsc_228: bool,
    /// 入力映像の画質調整 (パイプラインの先頭。カメラの有無に関わらずすべての映像に掛かる)
    pub input: InputParams,
    /// 映像入力 (カメラ・動画・ウィンドウ) を画面に合わせる方法
    pub source: SourceParams,
    /// 撮像管カメラ (入力映像の画質調整の後)
    pub camera: CameraParams,
    pub encoder: EncoderParams,
    /// 送出側コンポジット信号の同期・色信号の劣化
    pub signal: SignalParams,
    /// 垂直帰線区間 (VBI) に重畳するデータ・試験信号
    pub vbi: VbiParams,
    pub tape: TapeParams,
    /// 追加ダビング回数 (0 = 通常)。再生したコンポジット信号をデコードせず次のデッキへ録画・再生することを
    /// この回数だけ繰り返し、VHS の多重コピーを再現する。同期信号の劣化も世代ごとに積み重なる
    pub dubs: u32,
    /// DV の記録・再生 (tape.format が DV / Digital8 のとき)
    pub dv: DvParams,
    /// ベータカムの C トラックと内蔵 TBC (tape.format がベータカム / ベータカム SP のとき)
    pub betacam: BetacamParams,
    /// 1 インチ Type C の再生機の TBC とシンクヘッド (tape.format が Type C のとき)
    pub type_c: TypeCParams,
    /// DVD-Video の MPEG-2/MPEG-1 記録・再生とプレイヤー接続
    pub dvd: DvdVideoParams,
    /// Video CD 2.0 の MPEG-1 記録・再生 (MPEG-1 System / CD-ROM XA)
    pub vcd: rarvs_vcd::VcdParams,
    /// LaserDisc (LaserVision) の CAV/CLV 機構・FM 映像・VBI・ディスク欠陥
    pub ld: LdParams,
    /// RCA SelectaVision CED の溝・針・静電容量の読み取り・プレイヤー (docs/ced.md)
    pub ced: CedParams,
    pub transport: TransportParams,
    /// 早送り・巻き戻し・一時停止のときのデッキの動き。動画ファイルのプレビューで GUI 側が使う
    pub deck: DeckParams,
    /// 再生機のタイムベースコレクタ (テープの後、受像機の前)
    pub tbc: TbcParams,
    /// VCR → TV の RF (アンテナ) 接続
    pub rf: RfParams,
    /// 再生機 → 受像機の AV ケーブルで乗るノイズ (RF・ダイレクト接続では使わない)
    pub cable: CableParams,
    pub decoder: DecoderParams,
    /// デジタルキャプチャ (ADC・色差間引き・圧縮)
    pub capture: CaptureParams,
    /// 音声トラック (書き出し時に適用)
    pub audio: AudioParams,
    pub output: OutputParams,
    pub osd: OsdParams,
    /// タイムコードの表示
    pub timecode: TimecodeParams,
    /// ブラウン管の表示 (RetroArch slang シェーダー)。rarvs-ntsc 自体は使わず、GUI 側の GPU 処理で適用する
    pub crt: CrtParams,
    /// 静止画入力の配置・パン。rarvs-ntsc 自体は使わず、GUI 側で入力画像を作るときに使う
    pub image: ImageParams,
    /// MUSE (アナログハイビジョン) の送出・受信。rarvs-ntsc 自体は使わず、GUI 側で `rarvs-muse` を呼ぶ。
    /// 有効にすると VHS / NTSC の経路の代わりに MUSE の経路を通す
    pub muse: MuseParams,
    /// W-VHS (家庭用ハイビジョン VTR) の記録・再生。rarvs-ntsc 自体は使わず、GUI 側で `rarvs-wvhs` を呼ぶ。
    /// 有効にすると VHS / NTSC の経路の代わりに W-VHS の経路を通す (MUSE も有効なら MUSE の受信画を W-VHS で録る)
    pub wvhs: WvhsParams,
    /// 乱数シード (同じシードなら同じ劣化パターン)
    pub seed: u64,
}

impl Params {
    /// 使うテレビ方式のタイミング (`standard` と `ntsc_228` から決まる)
    pub fn tv(&self) -> &'static crate::timing::Standard {
        self.standard.spec_with(self.ntsc_228)
    }

    /// 実際に使う受像機への接続。Type C はコンポジットを記録し、チューナの出力もコンポジットなので、
    /// `output.connection` によらずコンポジットになる (テープを通さないなら、RF をどちらの位置に入れても受像機のチューナで受ける)
    pub fn connection(&self) -> Connection {
        let type_c = self.tape.enabled && self.tape.format.is_direct_composite();
        let tuner = self.rf.enabled && (!self.tape.enabled || self.rf.placement.after_tape());
        if type_c || tuner { Connection::Composite } else { self.output.connection }
    }

    /// 受像機まで AV ケーブルでつなぐか (デッキ・カメラの映像端子から。RF とダイレクトは別のケーブル)
    pub fn av_cable(&self) -> bool {
        let tuner = self.rf.enabled && (!self.tape.enabled || self.rf.placement.after_tape());
        !tuner && self.connection() != Connection::Direct
    }

    /// 取り込んだ信号 (コンポジットか Y/C) を入力にするときの設定。映像から信号を作る段と、画像のまま扱う経路を切る。
    /// `through_tape` なら、選んでいるアナログのテープに通す (DV とベータカムは信号のままでは記録できないので通さない)
    pub fn for_signal(&self, standard: TvStandard, through_tape: bool) -> Self {
        let mut p = self.clone();
        (p.standard, p.ntsc_228) = (standard, false);
        (p.camera.enabled, p.encoder.enabled) = (false, true);
        (p.muse.enabled, p.wvhs.enabled) = (false, false);
        (p.ld.enabled, p.ced.enabled, p.dvd.enabled, p.vcd.enabled) = (false, false, false, false);
        p.tape.enabled = through_tape && !p.tape.format.is_digital() && !p.tape.format.is_betacam();
        p
    }

    /// ハイビジョン (MUSE / W-VHS) の経路を通す
    pub fn hd(&self) -> bool {
        self.muse.enabled || self.wvhs.enabled
    }

    /// 音声処理へ渡す周辺条件 (テレビ方式・磁性体モデル・シード・トラッキングずれ)
    pub fn audio_env(&self) -> rarvs_fx::audio::AudioEnvironment {
        rarvs_fx::audio::AudioEnvironment {
            standard: self.standard,
            field_rate: self.tv().field_rate,
            seed: self.seed,
            tracking_error: self.transport.tracking_error,
            magnetic_model: self.tape.magnetic_model,
            magnetic_media: self.tape.magnetic_media,
            video: self.video_link(),
            rf: (self.rf.enabled && !self.hd()).then_some(self.rf),
        }
    }

    /// 映像のテープと音声が欠陥を共有するための情報。アナログのテープを通すときだけ (ハイビジョン経路・デジタル記録は別の誤りモデル)
    fn video_link(&self) -> Option<rarvs_fx::audio::VideoLink> {
        if !self.tape.enabled || self.tape.format.is_digital() || self.hd() {
            return None;
        }
        let s = self.tv();
        let hs_lines = self.transport.head_switch_lines as f32;
        let active_end = (s.active_raster_index(0) + s.field_lines) as f32;
        Some(rarvs_fx::audio::VideoLink {
            defects: crate::tape::defect_config(&self.tape, &self.transport, self.deck.tape_speed, s),
            // 映像の wow_samples は NTSC/PAL の標本化周波数での遅れ [サンプル]
            wow_s: self.transport.wow_samples / s.fs,
            wow_hz: self.transport.wow_hz,
            head_switch_frac: ((active_end - hs_lines) / s.raster_lines as f32).clamp(0.0, 1.0),
            start_field: 0,
            head_speed_mps: self.tape.writing_speed_mps.max(0.1),
        })
    }
}

/// 入力映像の画質調整。昔のビデオカメラの甘いレンズ・強い輪郭強調・色の癖などを作る。
/// 値はガンマ補正済み (表示用) の映像に対するもの。モデルの詳細は `adjust` モジュールを参照。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InputParams {
    pub enabled: bool,
    /// ぼけ (レンズ・光学ローパス) のガウス σ [画素]
    pub blur_px: f32,
    /// 輪郭強調の量 (0 = なし、負で細部を削る)。輝度だけに掛かる
    pub sharpness: f32,
    /// 輪郭強調の半径 (ガウス σ) [画素]。大きいほどハローが太い
    pub sharpness_radius_px: f32,
    /// 輪郭強調の方向 (異方性)。縦方向の細部に掛ける割合 (0 = 横方向だけ, 1 = 縦横同じ, 間は線形)
    pub sharpness_vertical: f32,
    /// コアリング: これより小さい細部 (雑音) は強調しない (0..1 の振幅)
    pub sharpness_coring: f32,
    /// 強調で足す量の上限 (0 = 無制限)
    pub sharpness_limit: f32,
    /// 明るさ (加算, 白 = 1)
    pub brightness: f32,
    /// コントラスト (中間 0.5 を中心にした倍率)
    pub contrast: f32,
    /// ガンマ (1 より大きいと中間調が明るくなる)
    pub gamma: f32,
    /// 彩度 (倍率)
    pub saturation: f32,
    /// 色相の回転 [度]
    pub hue_deg: f32,
    /// 色温度 (-1 = 青っぽい, 1 = 赤っぽい)。明るさは保つ
    pub color_temp: f32,
    /// 色かぶり (-1 = 緑, 1 = マゼンタ)
    pub tint: f32,
}

impl Default for InputParams {
    fn default() -> Self {
        Self {
            enabled: false,
            blur_px: 0.0,
            sharpness: 0.0,
            sharpness_radius_px: 1.0,
            sharpness_vertical: 1.0,
            sharpness_coring: 0.0,
            sharpness_limit: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            hue_deg: 0.0,
            color_temp: 0.0,
            tint: 0.0,
        }
    }
}

pub use rarvs_tubecam::CameraParams;

/// FM の RF で Jiles-Atherton の記録を計算するオーバーサンプリング倍率。
/// 磁化の高調波が折り返して輝度に乗るので、倍率が高いほど正確で遅い
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JaOversample {
    X4,
    #[default]
    X8,
    X16,
}

impl JaOversample {
    pub fn factor(self) -> usize {
        match self {
            Self::X4 => 4,
            Self::X8 => 8,
            Self::X16 => 16,
        }
    }
}

/// テープのフォーマット (表示・既定値の選択用のラベル。信号処理は下の数値パラメータで決まる)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TapeFormat {
    #[default]
    Vhs,
    Svhs,
    Beta,
    SuperBeta,
    Video8,
    Hi8,
    /// DV (MiniDV)。デジタル記録なので、アナログのテープ処理の代わりに `dv` の設定で処理する
    Dv,
    /// Digital8 (Hi8 のテープに DV 方式で記録)
    Digital8,
    /// ベータカム (酸化鉄テープ、IEC type L Mode I)。輝度と色差を別のトラックに記録する ([`rarvs_betacam`])
    Betacam,
    /// ベータカム SP (メタルテープ、Mode II)
    BetacamSp,
    /// U マチック (3/4 インチ、標準 = Lo-band)。低域変換方式で、VHS より書き込み速度が速くトラックが広い
    Umatic,
    /// U マチック SP (搬送波を上げた高画質版)
    UmaticSp,
    /// 1 インチ Type C。コンポジット信号をそのまま FM 記録する ([`rarvs_typec`])
    TypeC,
    /// Hi8 XR。搬送波は Hi8 のまま、音声 (AFM) の帯域を避けるフィルタを外して輝度の帯域を広げたもの (docs/hi8-xr-vhs-c.md)
    Hi8Xr,
    /// VHS-C。トラックは VHS と同じで、小径ドラムの 4 本のヘッドで記録する ([`TapeFormat::is_compact_vhs`])
    VhsC,
    /// S-VHS-C
    SvhsC,
    /// 数値を個別に調整したもの
    Custom,
}

impl TapeFormat {
    /// デジタル記録 (DV 方式) のフォーマットか
    pub fn is_digital(self) -> bool {
        matches!(self, TapeFormat::Dv | TapeFormat::Digital8)
    }

    /// 輝度と色差を別のトラックに記録する (ベータカム) フォーマットか。低域変換クロマのテープ処理は通らない
    pub fn is_betacam(self) -> bool {
        matches!(self, TapeFormat::Betacam | TapeFormat::BetacamSp)
    }

    /// トラックの並びとアジマスが VHS のフォーマットか (カスタムも VHS として扱う)
    pub fn is_vhs(self) -> bool {
        matches!(self, TapeFormat::Vhs | TapeFormat::Svhs | TapeFormat::VhsC | TapeFormat::SvhsC | TapeFormat::Custom)
    }

    /// 小径ドラム (直径 2/3、巻き付け 270°、4 ヘッド) のカメラで記録・再生するフォーマットか
    pub fn is_compact_vhs(self) -> bool {
        matches!(self, TapeFormat::VhsC | TapeFormat::SvhsC)
    }

    /// コンポジット信号を Y/C に分けずに FM 記録する (1 インチ Type C) フォーマットか。低域変換クロマのテープ処理は通らない
    pub fn is_direct_composite(self) -> bool {
        self == TapeFormat::TypeC
    }
}

pub use rarvs_betacam::BetacamParams;
pub use rarvs_typec::TypeCParams;
/// DV の記録・再生。符号化 (25 Mbps 固定長) とテープのエラーの出方を決める
pub use rarvs_dv::DvParams;
pub use rarvs_dvdvideo::DvdVideoParams;

/// 長時間モードの非線形エンファシスを使うか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NonlinearEmphasisMode {
    /// VHS の EP・LP だけで使う (規格どおり)
    #[default]
    Auto,
    On,
    Off,
}

impl NonlinearEmphasisMode {
    pub fn enabled(self, format: TapeFormat, speed: rarvs_tape::deck::TapeSpeed) -> bool {
        match self {
            Self::Auto => matches!(format, TapeFormat::Vhs | TapeFormat::VhsC | TapeFormat::Custom) && speed != rarvs_tape::deck::TapeSpeed::Sp,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// Simple モデルの輝度ノイズの周波数の形
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LumaNoiseShape {
    /// FM の復調で出る形。搬送波に足した平坦な雑音は、復調すると周波数に比例して増える (実測の VHS の形)
    #[default]
    Fm,
    /// 復調のあとで平坦な雑音 (以前のモデル)。ディエンファシスで高域が落ち、横に太い粒になる
    Flat,
}

/// 輝度の FM 記録のモデル
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LumaModel {
    /// ベースバンドの近似: 帯域制限 + 加算ノイズ + 確率的なベアディング (軽い)
    #[default]
    Simple,
    /// FM の変調・伝送路・復調を実際に計算する (搬送波周波数・RF レベルで画質が決まる)
    Fm,
}

/// 再生輝度 EQ の 1 バンドの種類
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EqKind {
    /// 中心周波数のまわりだけを上げ下げする (LC 共振のピーキング)
    #[default]
    Peaking,
    /// 周波数より下をまとめて上げ下げする
    LowShelf,
    /// 周波数より上をまとめて上げ下げする
    HighShelf,
}

/// 再生輝度 EQ の 1 バンド。`gain_db` = 0 なら何もしない
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EqBand {
    pub kind: EqKind,
    /// 中心周波数 (シェルフは折れ点) [MHz]
    pub freq_mhz: f32,
    pub gain_db: f32,
    /// 鋭さ。大きいほど幅が狭い
    pub q: f32,
}

impl Default for EqBand {
    fn default() -> Self {
        Self { kind: EqKind::Peaking, freq_mhz: 1.3, gain_db: 0.0, q: 1.0 }
    }
}

impl EqBand {
    /// サンプリング周波数 `fs` でのフィルタ (範囲外の値は安定な範囲に収める)
    pub fn biquad(&self, fs: f32) -> crate::filter::Biquad {
        use crate::filter::Biquad;
        let (fc, q, gain) = (self.freq_mhz.max(0.01) * 1e6, self.q.clamp(0.1, 10.0), self.gain_db.clamp(-24.0, 24.0));
        match self.kind {
            EqKind::Peaking => Biquad::peaking_at(fc, q, gain, fs),
            EqKind::LowShelf => Biquad::shelf_q_at(false, fc, q, gain, fs),
            EqKind::HighShelf => Biquad::shelf_q_at(true, fc, q, gain, fs),
        }
    }
}

/// 再生輝度 EQ のバンド数
pub const LUMA_EQ_BANDS: usize = 4;

/// 再生輝度のパラメトリック EQ (FM 復調・ディエンファシス・再生ピーキングの後)。
/// デッキごとに違う復調出力のピーキング回路やピクチャーコントロールの特性を作る
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LumaEqParams {
    pub enabled: bool,
    pub bands: [EqBand; LUMA_EQ_BANDS],
}

impl Default for LumaEqParams {
    fn default() -> Self {
        let band = |freq_mhz| EqBand { freq_mhz, ..EqBand::default() };
        Self { enabled: false, bands: [band(0.5), band(1.3), band(2.0), band(3.0)] }
    }
}

impl LumaEqParams {
    /// 全バンドの縦続接続 (無効、または全バンド 0 dB なら段数 0)
    pub fn cascade(&self, fs: f32) -> crate::filter::Cascade {
        let active = self.bands.iter().filter(|b| self.enabled && b.gain_db.abs() >= 1e-4);
        crate::filter::Cascade::new(&active.map(|b| b.biquad(fs)).collect::<Vec<_>>())
    }
}

/// 記録・テープ媒体・再生の信号経路
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TapeParams {
    /// false ならテープを通さない (放送をそのまま受像)
    pub enabled: bool,
    /// フォーマット (GUI の既定値の選択に使うラベル)
    pub format: TapeFormat,
    /// 輝度の FM 記録のモデル
    pub luma_model: LumaModel,

    // --- FM 記録 (luma_model = Fm のときに使う) ---
    /// シンクチップの搬送波周波数 [MHz]
    pub fm_sync_mhz: f32,
    /// ホワイトピークの搬送波周波数 [MHz]
    pub fm_white_mhz: f32,
    /// 再生伝送路 (ヘッド・テープ・再生アンプ) の帯域 [MHz]。狭いほど白のエッジでベアディングが出る
    pub fm_channel_mhz: f32,
    /// 再生 RF の検波方式。ベータカムと Type C (包絡線で計算するモデル) には効かない
    pub fm_demod: FmDemod,
    /// RF ノイズ (伝送路の帯域内の rms、搬送波振幅 1 に対する比)。VHS の既定の帯域では 0.022 が市販の SP テープ 1 本の実測と同じ
    pub fm_noise: f32,
    /// ビデオヘッドとテープの相対速度 (書き込み速度) [m/s]。VHS NTSC ≒ 5.8、PAL ≒ 4.85、8mm NTSC ≒ 3.75。
    /// 同じスペーシングでも遅いほど波長が短くなり損失が大きい
    pub writing_speed_mps: f32,
    /// 再生 EQ が想定していない余分なヘッド・テープ間隔 [µm] (ヘッドの汚れ・テープの浮きや摩耗)。
    /// 損失は 54.6 d/λ [dB] で、搬送波の高い白ほど大きく落ちて S/N が下がる。0 で無効
    pub head_spacing_um: f32,
    /// 再生 EQ が補っているヘッドとテープの損失を、間隔に直した値 [µm]。信号は EQ で平らに戻るが、ヘッドアンプの雑音は
    /// 戻すぶん持ち上がるので、搬送波の高い白ほど雑音が増える (ブランキングの雑音の量は変えない)。
    /// 既定の 0.27 は市販の VHS 2 本の RF の実測 (1 MHz あたり 2.9 dB と 2.2 dB) の平均。0 で無効
    pub head_loss_um: f32,
    /// 低域変換クロマの周波数 [kHz]
    pub color_under_khz: f32,
    /// 低域変換クロマの記録レベル (バースト振幅のとき、搬送波振幅 1 に対する比)。輝度へのモアレになる
    pub color_under_level: f32,

    // --- 輝度 (FM 記録) 経路 ---
    /// 輝度記録帯域 [MHz] (VHS SP ≒ 3.0, LP/EP はさらに狭い)
    pub luma_bw_mhz: f32,
    /// 記録エンファシス量 [dB]
    pub emphasis_db: f32,
    /// エンファシスのコーナー周波数 [MHz]
    pub emphasis_mhz: f32,
    /// 長時間モードの非線形エンファシス。小さい振幅の高域ほど強く記録し、再生で戻して雑音を減らす
    pub nonlinear_emphasis: NonlinearEmphasisMode,
    /// エンファシス後のホワイトクリップ [IRE]
    pub white_clip_ire: f32,
    /// FM 過変調で反転が起きる閾値 [IRE] (ベアディング。Simple モデルのみ)
    pub bearding_threshold_ire: f32,
    /// ベアディングの強さ
    pub bearding_strength: f32,
    /// FM 復調で出る輝度ノイズの量 [IRE] (Simple モデルのみ)。形が `Fm` のときは、VHS で 2 が市販の SP テープ 1 本の実測と同じ。
    /// `Flat` のときはディエンファシス前の rms
    pub luma_noise_ire: f32,
    /// 輝度ノイズの周波数の形 (Simple モデルのみ)
    pub luma_noise_shape: LumaNoiseShape,
    /// 再生ピーキング [dB] (負で甘く、正でシャープ)
    pub sharpness_db: f32,
    /// 再生輝度のパラメトリック EQ
    pub luma_eq: LumaEqParams,

    // --- 色 (低域変換記録) 経路 ---
    /// 低域変換クロマの帯域 (片側) [kHz]
    pub chroma_bw_khz: f32,
    /// クロマ AM ノイズ (rms) [IRE]
    pub chroma_noise_ire: f32,
    /// 再生時のクロマ位相誤差 (rms) [deg]
    pub chroma_phase_noise_deg: f32,
    /// 再生した色と、色を合わせる基準の発振器の周波数の差 [Hz]。RF が落ちてバーストが読めないあいだ、
    /// 色の位相がこの速さでずれていき、ノイズ帯の下で色相が回りながら戻る。0 で無効
    pub chroma_lock_error_hz: f32,
    /// バーストが読めるようになってから、色の位相が戻る時定数 [ライン]
    pub chroma_lock_lines: f32,
    /// 隣のトラックから漏れる低域変換クロマの量 (1 = トラックとヘッドの幅・アジマス・波長からの計算どおり)。
    /// 色の波長は長く、アジマスだけでは落としきれない。アジマス記録をしない方式 (U マチックなど) には効かない
    pub chroma_crosstalk: f32,
    /// 漏れた色を打ち消すデッキのくし形 (NTSC は 1H、PAL は 2H 前との平均)。
    /// 色の縦の解像度が下がり、ダビングのたびに色が下へずれる
    pub chroma_comb: bool,
    /// テープ表面の粗さによる変調雑音の量 (1 = 市販の VHS SP テープ 1 本の実測)。
    /// ヘッドとテープの間隔の揺れが搬送波の位相と色の振幅を揺らし、横に伸びた雑音になる
    pub modulation_noise: f32,
    /// 輝度に対するクロマの遅延 [サンプル] (Y/C 遅延誤差)。フィルタの群遅延は VCR の Y/C 遅延の整合で打ち消され、
    /// 画面上に残る色のずれはこの値だけになる (正で色が右へ)
    pub chroma_delay_samples: i32,
    /// 磁性体モデル
    pub magnetic_model: MagneticModel,
    /// 磁性体の種類 (J-A のときに使う)
    pub magnetic_media: MagneticMedia,
    /// J-A: FM 輝度の RF の解き方 (表引き / 厳密)
    pub ja_solver: JaSolver,
    /// J-A: FM 輝度の記録を計算するオーバーサンプリング倍率
    pub ja_oversample: JaOversample,
    /// J-A: FM 搬送波の記録磁界の振幅 [保磁力 Hc の倍数]。2 で再生 RF が基準の大きさ。
    /// 小さいと RF が弱くノイズが増え、大きいと飽和して搬送波と色の相互変調が増える。色のバイアスでもある
    pub rf_drive_hc: f32,
    /// 磁気飽和の起点となるクロマ振幅 [IRE]
    pub saturation_ire: f32,
    /// FM 輝度の RF の飽和レベル (記録搬送波の振幅 = 1 に対する比)。
    /// 搬送波と低域変換クロマの相互変調 (輝度のモアレ) と搬送波の歪みになる (磁性体モデルが線形なら無効)
    pub rf_saturation: f32,

    // --- ドロップアウト ---
    /// 1 ラインあたりのドロップアウト発生確率
    pub dropout_rate: f32,
    /// ドロップアウト平均長 [サンプル]
    pub dropout_length: f32,
    /// ドロップアウトでテープがヘッドから浮く量の目安 [µm] (実際は 0.3 倍から、平均 1.3 倍の裾の長い分布)。
    /// 浅いものは搬送波の高い白い部分だけが崩れ、深いものは RF が消える
    pub dropout_depth_um: f32,
    /// DOC がドロップアウトとして検出する RF レベルの低下 [dB] (中心搬送波で)。これより浅いものはそのまま再生される
    pub doc_threshold_db: f32,
    /// ドロップアウト補償 (1H 前のラインで置換)
    pub dropout_compensation: bool,
    /// ドロップアウトが始まってから DOC が置き換え始めるまでの遅れ [サンプル]。欠落の頭に短いちらつきが残る
    pub doc_delay_samples: f32,
    /// RF が戻ってから DOC が置き換えをやめるまでの遅れ [サンプル]
    pub doc_hold_samples: f32,
    /// DOC が前のラインで続けて置き換える長さの上限 [ライン]。これより長い欠落は砂嵐か灰色 (`doc_gray`) になる。0 で上限なし
    pub doc_max_lines: f32,
    /// トラッキングずれや特殊再生のノイズバーも、ドロップアウトとして補償する (業務用デッキ)
    pub doc_noise_bars: bool,
    /// 前のラインで置き換えられないところを灰色で埋める
    pub doc_gray: bool,
    /// 灰色の明るさ [IRE]
    pub doc_gray_ire: f32,

    // --- テープの物理的な傷み ---
    /// しわ・折れ目 (クリース) の発生頻度 [回/分]
    pub crease_rate: f32,
    /// 1 回のしわが画面に現れる長さ [フィールド]
    pub crease_fields: f32,
    /// 縦傷 (テープの走行方向に走る傷) の発生頻度 [回/分]。画面の同じ高さに短い横筋が出続ける。
    /// 深さは `dropout_depth_um` に従う
    pub scratch_rate: f32,
    /// 1 本の縦傷が続く長さ [フィールド]
    pub scratch_fields: f32,
    /// ヘッドの目詰まり (画面全体が一瞬ノイズに埋もれる) の発生頻度 [回/分]
    pub head_clog_rate: f32,
}

impl Default for TapeParams {
    fn default() -> Self {
        Self {
            enabled: true,
            format: TapeFormat::Vhs,
            luma_model: LumaModel::Simple,
            fm_sync_mhz: 3.4,
            fm_white_mhz: 4.4,
            fm_channel_mhz: 5.5,
            fm_demod: FmDemod::ZeroCross,
            fm_noise: 0.022,
            writing_speed_mps: 5.8,
            head_spacing_um: 0.0,
            head_loss_um: 0.27,
            color_under_khz: 629.0,
            color_under_level: 0.1,
            luma_bw_mhz: 3.0,
            emphasis_db: 10.0,
            emphasis_mhz: 0.6,
            nonlinear_emphasis: NonlinearEmphasisMode::Auto,
            white_clip_ire: 150.0,
            bearding_threshold_ire: 180.0,
            bearding_strength: 1.0,
            luma_noise_ire: 2.0,
            luma_noise_shape: LumaNoiseShape::Fm,
            sharpness_db: 0.0,
            luma_eq: LumaEqParams::default(),
            chroma_bw_khz: 500.0,
            chroma_noise_ire: 1.0,
            chroma_phase_noise_deg: 3.0,
            chroma_lock_error_hz: -150.0,
            chroma_lock_lines: 18.0,
            chroma_crosstalk: 1.0,
            chroma_comb: true,
            modulation_noise: 1.0,
            chroma_delay_samples: 3,
            magnetic_model: MagneticModel::Tanh,
            magnetic_media: MagneticMedia::Cobalt,
            ja_solver: JaSolver::Table,
            ja_oversample: JaOversample::X8,
            rf_drive_hc: 2.0,
            saturation_ire: 50.0,
            rf_saturation: 1.5,
            dropout_rate: 0.00028,
            dropout_length: 400.0,
            dropout_depth_um: 0.8,
            doc_threshold_db: 20.0,
            dropout_compensation: true,
            doc_delay_samples: 7.0,
            doc_hold_samples: 14.0,
            doc_max_lines: 20.0,
            doc_noise_bars: false,
            doc_gray: false,
            doc_gray_ire: 50.0,
            crease_rate: 0.0,
            crease_fields: 20.0,
            scratch_rate: 0.0,
            scratch_fields: 60.0,
            head_clog_rate: 0.0,
        }
    }
}

/// タイムコード表示の位置
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TimecodePosition {
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    #[default]
    Bottom,
    BottomRight,
}

impl TimecodePosition {
    /// (横, 縦) の位置。0 = 左・上、1 = 中央、2 = 右・下
    pub fn anchor(self) -> (u8, u8) {
        match self {
            Self::TopLeft => (0, 0),
            Self::Top => (1, 0),
            Self::TopRight => (2, 0),
            Self::BottomLeft => (0, 2),
            Self::Bottom => (1, 2),
            Self::BottomRight => (2, 2),
        }
    }
}

/// タイムコードの表示 (`TCR.00:00:00;00`)。
///
/// 普通はデッキの出力に重ね、再生信号に VITC か LaserDisc のコードがあればそれを読む。読めなければ入力の位置から作り、
/// 文の中の `{tcr}` を `T*R` にする (ソニーのベータカムのデッキと同じ)。
/// フォント・文字サイズ・不透明度・日時は `OsdParams` の設定を使う (OSD の表示がオフでも)。
/// `burn` なら録画する映像に焼き込み、値は VITC を通さず入力の位置から直接作る
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TimecodeParams {
    pub enabled: bool,
    /// 表示する文。`{tcr}` = 見出しの `TCR` (VITC を読めないときは `T*R`)、`{tc}` = 時:分:秒:フレーム、`{hh}` `{mm}` `{ss}` `{ff}` = 各桁、
    /// `{sep}` = フレームの前の記号 (ドロップフレームなら `;`)、`{frame}` = 通しのフレーム数、`{field}` = フィールド (1 / 2)、
    /// `{field:*}` = スチルの第 2 フィールドだけ `*`、`{ld}` = LaserDisc の番号 (CAV) か時間 (CLV)、`{chapter}` = チャプタ、
    /// `\n` = 改行。`{hh:1}` のように桁数を付けられる ([`Timecode::expand`](rarvs_composite::vbi::Timecode::expand))。
    /// OSD のタグと置換も使える
    pub format: String,
    /// NTSC をドロップフレームで数える (`start` とともに、VITC と OSD の要素の値にも効く)
    pub drop_frame: bool,
    /// 先頭のフレームの値 (`01:00:00:00`)
    pub start: String,
    pub position: TimecodePosition,
    /// 画面の端から文字の枠までの余白 [画素] (横は中央揃えでは使わない)
    pub margin_x: u32,
    pub margin_y: u32,
    /// テープに録画する映像へ焼き込む
    pub burn: bool,
    /// 文字の後ろを黒く塗る
    pub background: bool,
}

impl Default for TimecodeParams {
    fn default() -> Self {
        Self {
            enabled: false,
            format: "{tcr}.{tc}{field:*}".into(),
            drop_frame: true,
            start: "00:00:00:00".into(),
            position: TimecodePosition::Bottom,
            margin_x: 56,
            margin_y: 36,
            burn: false,
            background: true,
        }
    }
}

impl TimecodeParams {
    /// 数え方と開始値
    pub fn clock(&self) -> TimecodeClock {
        TimecodeClock { drop_frame: self.drop_frame, start: TimecodeClock::parse_start(&self.start) }
    }
}

/// テープ走行系・ヘッド (時間軸誤差)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TransportParams {
    /// ライン単位の時間軸ジッタ (rms) [サンプル]
    pub jitter_samples: f32,
    /// ジッタのライン間相関 (0..1)
    pub jitter_correlation: f32,
    /// ワウ・フラッタ振幅 [サンプル]
    pub wow_samples: f32,
    /// ワウ・フラッタ周波数 [Hz]
    pub wow_hz: f32,
    /// 有効映像の下端からヘッド切替のラインまでのライン数。切替はそのラインの途中で起きる
    pub head_switch_lines: usize,
    /// ヘッド切替で再生信号の時間軸が飛ぶ量 [サンプル] (正で右)。テープの伸縮・張力の違いによるもので、
    /// 毎回同じ向きに飛び、次の切替までに少しずつ戻る
    pub head_switch_offset: f32,
    /// 2 本のヘッドの取付位置の誤差による時間差 [サンプル]。飛びの向きがフィールドごとに逆になる
    pub head_switch_alternate: f32,
    /// ヘッド切替の飛びのフィールドごとのばらつき (rms) [サンプル]
    pub head_switch_jitter: f32,
    /// 再生時と録画時の、ドラムとテープの摩擦係数の差。張力は巻き付けに沿って指数関数で増えるので、差があると
    /// 1 走査の間に時間軸が弓なりにずれる (実測に合わせると市販の SP テープで −0.01、自家録画テープで −0.11。既定値はその間)
    pub friction_diff: f32,
    /// 片方のヘッドの走査の始まりに出る時間軸のずれ [サンプル]。約 35 ラインの時定数で消える (2 本のヘッドの突き出し量の差など)。
    /// 実測に合わせると市販の SP テープで −10、自家録画テープで −2.5。既定値はその間
    pub head_entry_samples: f32,
    /// ヘッド切替で FM 搬送波の位相が飛んで出るパルスの量 (1 = 計算どおり)
    pub head_switch_noise: f32,
    /// 画面上部のスキュー (テープ張力誤差) [サンプル]
    pub skew_samples: f32,
    /// トラッキングずれ (0..1)。ノイズバーが現れる
    pub tracking_error: f32,
    /// ノイズバーの移動速度 [ライン/フィールド]
    pub tracking_speed: f32,
    /// 垂直方向の揺れ (rms) [ライン]。安物デッキの V ジッタ
    pub vertical_jitter: f32,
}

impl Default for TransportParams {
    fn default() -> Self {
        Self {
            jitter_samples: 0.4,
            jitter_correlation: 0.9,
            wow_samples: 0.0,
            wow_hz: 8.0,
            head_switch_lines: 3,
            head_switch_offset: 10.0,
            head_switch_alternate: 0.0,
            head_switch_jitter: 0.0,
            friction_diff: -0.06,
            head_entry_samples: -6.0,
            head_switch_noise: 1.0,
            skew_samples: 0.0,
            tracking_error: 0.0,
            tracking_speed: 1.5,
            vertical_jitter: 0.0,
        }
    }
}

/// 再生機 → 受像機の接続。テープを通さないときは、カメラやゲーム機などの映像出力を受像機へ直接つなぐ。
/// RF で受像機につなぐとき・Type C のテープはコンポジットになる ([`Params::connection`])
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    /// コンポジット (映像端子 1 本)。受像機で Y/C 分離するのでドットクロール・クロスカラーが出る
    #[default]
    Composite,
    /// S 映像 (Y/C 分離のまま)
    SVideo,
    /// コンポーネント (Y, Pb, Pr = B-Y, R-Y)。デッキの中で色を復調して色差のまま送る。
    /// 受像機は Y/C 分離も色副搬送波の同期もしないので、ドットクロール・クロスカラー・色相の揺れが出ない
    Component,
    /// ダイレクト (デジタル / HDMI)。デッキの中で Y・色差を標本化してデジタルのまま送る。
    /// 受像機のアナログ処理 (輪郭補正・ガンマ・画質調整) を通らず、色差は [`OutputParams::direct_sampling`] で間引かれる。
    /// DV・ベータカムと、テープを通さないときは、映像をデジタルのまま出す
    Direct,
}

impl Connection {
    /// Y/C を分けたまま (S 映像以上) 送るか
    pub fn separates_yc(self) -> bool {
        self != Connection::Composite
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OutputParams {
    pub deinterlace: Deinterlace,
    pub deinterlace_params: DeinterlaceParams,
    /// 再生機 → 受像機の接続
    pub connection: Connection,
    /// ダイレクト接続の色差の標本化
    pub direct_sampling: ChromaSampling,
    /// 最終画面の縦横比。経路の出力 (4:3 / 16:9) を 4:3 / 16:9 へ変換する
    pub screen_aspect: ScreenAspect,
    /// 4:3 / 16:9 への変換方法 (引き伸ばし / 縦横比を保ってレターボックス / 切り落とし)
    pub aspect_mode: AspectMode,
    /// 変換で出る帯 (レターボックス / ピラーボックス)
    pub bars: BarParams,
}

impl OutputParams {
    /// 最終画面への変換の設定
    pub fn screen(&self) -> ScreenParams {
        ScreenParams { target: self.screen_aspect, mode: self.aspect_mode, bars: self.bars }
    }
}

/// MUSE デコーダの種類
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MuseDecoderMode {
    /// フルスペック: 静止部・動き部を動き検出で適応混合する
    #[default]
    Full,
    /// 簡易型: すべてフィールド内補間 (常に動き部)
    IntraField,
    /// すべて静止部 (フレーム間・フィールド間補間)
    InterFrame,
}

/// MUSE (ITU-R BO.786) のエンコード → 伝送 → デコード。
/// 1125/60 のフレーム (処理格子 1122×1032、16:9) 単位で処理する
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MuseParams {
    pub enabled: bool,
    /// GPU (rarvs-muse の gpu feature) で処理する。使える GPU が無ければ CPU (rarvs-muse) に戻る
    pub gpu: bool,
    /// 線形・非線形エンファシス (送出側で掛け、受信側で戻す)
    pub emphasis: bool,
    /// 全体動きベクトルを推定して送る (偽ならゼロ)
    pub motion_vectors: bool,
    /// 動き情報 (制御信号 b16–b18) を前フレームとの差から自動で決める (偽なら「完全静止」)
    pub auto_motion_info: bool,
    pub decoder_mode: MuseDecoderMode,
    /// 動き検出のしきい値 [符号値] (下限以下は静止、上限以上は動き)
    pub motion_threshold_low: f32,
    pub motion_threshold_high: f32,
    /// 伝送路の白色雑音の rms [符号値] (黒 16 〜 白 239)。同期・制御信号にも乗る
    pub noise: f32,
    /// 伝送路の利得の誤差 [%] (受信側はクランプラインからレベルを推定して戻す)
    pub gain_error_pct: f32,
    /// 伝送路の帯域制限を有効にする
    pub channel_filter: bool,
    /// 伝送路の帯域 [MHz]
    pub channel_mhz: f32,
}

impl Default for MuseParams {
    fn default() -> Self {
        Self {
            enabled: false,
            gpu: true,
            emphasis: true,
            motion_vectors: true,
            auto_motion_info: true,
            decoder_mode: MuseDecoderMode::Full,
            motion_threshold_low: 2.0,
            motion_threshold_high: 6.0,
            noise: 0.0,
            gain_error_pct: 0.0,
            channel_filter: false,
            channel_mhz: 8.1,
        }
    }
}

/// W-VHS HD モード (ハイビジョンを 2 トラックの TCI 信号で FM 記録する)。1125/60 のフレーム単位で処理する
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WvhsParams {
    pub enabled: bool,
    /// 記録時のテンポラル・エンファシス (逆残像を足す)
    pub rec_temporal: bool,
    /// 再生時のテンポラル・ディエンファシス (フレーム巡回型 NR)。記録と合わないと逆残像・残像が出る
    pub play_temporal: bool,
    /// RF ノイズ (搬送波振幅 1 に対する rms)
    pub noise: f32,
    /// 再生伝送路の帯域 [MHz]
    pub channel_mhz: f32,
    /// Main トラックの復調利得の Sub に対する誤差 [%]
    pub gain_mismatch_pct: f32,
    /// Main トラックの復調オフセットの Sub に対する誤差 [%]
    pub offset_mismatch: f32,
    /// 再生 RF レベル (0..1)
    pub sub_rf: f32,
    pub main_rf: f32,
    /// ワウ [ns]、ジッタ (ランダムウォークの 1 歩) [ns]、ヘッドごとのジッタ [ns]、トラック間のスキュー [ns]
    pub wow_ns: f32,
    pub jitter_ns: f32,
    pub head_jitter_ns: f32,
    pub skew_ns: f32,
    /// トラックあたり 1 フィールドのドロップアウトの平均個数と平均の長さ [µs]
    pub dropouts_per_field: f32,
    pub dropout_us: f32,
    /// 1 フィールドあたりヘッドが目詰まりし始める確率と、平均の長さ [フィールド]
    pub clog_rate: f32,
    pub clog_fields: f32,
    /// トラックごとの TBC と補正範囲 [µs]
    pub tbc: bool,
    pub tbc_range_us: f32,
    /// CAL によるトラック間のレベル補正
    pub cal: bool,
    /// ドロップアウト補償 (読めないトラックの補間を含む)
    pub doc: bool,
    /// 垂直ブランキングの DATA ラインを画像の上端に出す (実機のモニタで帰線が見える状態)
    pub show_blanking: bool,
}

impl Default for WvhsParams {
    fn default() -> Self {
        Self {
            enabled: false,
            rec_temporal: true,
            play_temporal: true,
            noise: 0.03,
            channel_mhz: 15.0,
            gain_mismatch_pct: 0.0,
            offset_mismatch: 0.0,
            sub_rf: 1.0,
            main_rf: 1.0,
            wow_ns: 300.0,
            jitter_ns: 2.0,
            head_jitter_ns: 5.0,
            skew_ns: 50.0,
            dropouts_per_field: 0.5,
            dropout_us: 8.0,
            clog_rate: 0.0,
            clog_fields: 20.0,
            tbc: true,
            tbc_range_us: 1.4,
            cal: true,
            doc: true,
            show_blanking: false,
        }
    }
}

/// ブラウン管シミュレーション。RetroArch の slang シェーダープリセット (.slangp) を
/// 最終出力に掛ける (crt-royale, crt-guest-advanced など)。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CrtParams {
    pub enabled: bool,
    /// プリセット (.slangp) のパス
    pub preset: String,
    /// 出力の高さ [px]。幅は 4:3 で決める (正方画素)
    pub height: u32,
    /// シェーダーパラメータの上書き (プリセットの既定値から変えたものだけ)
    pub params: std::collections::BTreeMap<String, f32>,
}

impl Default for CrtParams {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: String::new(),
            height: 1080,
            params: Default::default(),
        }
    }
}

/// 静止画を画面にどう合わせるか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    /// 縦横比を無視して画面いっぱいに引き伸ばす
    #[default]
    Stretch,
    /// 元画像の画素数を保つ
    Original,
    /// 縦横比を保って画面を覆う (はみ出した部分はパンで見る)
    Cover,
    /// 縦横比を保って画面に収める (余白は [`SourceParams::bars`])
    Contain,
    /// ドットクロック同期: 元画像の 1 画素を 4fsc の整数サンプル (横) × 整数ライン (縦) にそのまま置く
    /// (補間しない)。倍率は画面に収まる最大の整数 (640 → 1 サンプル、320 → 2 サンプル、200 → 2 ライン)。
    /// 横位置は副搬送波の 1 周期 (4 サンプル) 単位に揃えるので、画素の縞が副搬送波と同期して
    /// アーティファクトカラーになる。拡大率は使わない
    Pixel,
}

/// 静止画入力の配置とパン (カメラを振る動き)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ImageParams {
    pub fit: ImageFit,
    /// 拡大率 (1 = `fit` の大きさ)
    pub zoom: f32,
    /// 表示位置 (-1 = 左端/上端, 0 = 中央, 1 = 右端/下端)
    pub pan_x: f32,
    pub pan_y: f32,
    /// パンの速さ [画面幅/秒], [画面高さ/秒]。0 なら `pan_x`/`pan_y` の位置で止まる。端で折り返す
    pub speed_x: f32,
    pub speed_y: f32,
    /// HDR 画像 (OpenEXR) の露出 [EV]
    pub exposure_ev: f32,
    /// ドットクロック同期の配置で、画像を右へずらすサンプル数 (0..3)。副搬送波との位相が 90° ずつ変わり、
    /// アーティファクトカラーの色相が変わる
    pub pixel_phase: u8,
}

impl Default for ImageParams {
    fn default() -> Self {
        Self {
            fit: ImageFit::Stretch,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            speed_x: 0.0,
            speed_y: 0.0,
            exposure_ev: 0.0,
            pixel_phase: 0,
        }
    }
}

/// 映像入力 (カメラ・動画ファイル・ウィンドウキャプチャ) を画面にどう合わせるか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceFit {
    /// 縦横比を無視して画面いっぱいに引き伸ばす
    #[default]
    Stretch,
    /// 縦横比を保って画面に収める (余白は [`SourceParams::bars`])
    Contain,
    /// 縦横比を保って画面を覆い、はみ出す部分を切り落とす (16:9 を 4:3 に映すと左右が切れる)
    Cover,
    /// 元の画素数のまま置く。はみ出す部分は中央を切り取り、小さいときは [`SourceParams::bars`] で囲む
    Original,
}

/// 映像入力の配置。カメラ・動画ファイル・ウィンドウキャプチャを開くときと、
/// 設定を変えて開き直すときに使う (素子の画素数より前の段階)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SourceParams {
    pub fit: SourceFit,
    /// 余白の帯 (レターボックス / ピラーボックス)。静止画の余白にも使う
    pub bars: BarParams,
}

impl SourceParams {
    /// 見た目に効かない帯の設定を既定に戻したもの (入力を開き直すかどうかを比べるため)
    pub fn effective(self) -> Self {
        let bars = match (self.fit, self.bars.fill) {
            (SourceFit::Stretch | SourceFit::Cover, _) => BarParams::default(),
            (_, BarFill::Color) => BarParams { color: self.bars.color, ..Default::default() },
            (_, BarFill::Blur) => BarParams { color: BarColor::default(), ..self.bars },
        };
        Self { bars, ..self }
    }
}

impl From<SourceFit> for SourceParams {
    fn from(fit: SourceFit) -> Self {
        Self { fit, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 廃止した xBR の補間を使う古い設定は、OmniScale として読む
    #[test]
    fn old_xbr_smoothing_loads_as_omniscale() {
        let p: Params = serde_json::from_str(r#"{"osd":{"smoothing":"xbr","elements":[{"smoothing":"xbr"}]}}"#).unwrap();
        assert_eq!((p.osd.smoothing, p.osd.elements[0].smoothing), (OsdSmoothing::OmniScale, OsdSmoothing::OmniScale));
        assert!(!serde_json::to_string(&p).unwrap().contains("xbr"));
    }

    /// 映像と音声が同じテープの欠陥を共有できるのは、アナログのテープを通すときだけ
    #[test]
    fn audio_shares_defects_only_through_analog_tape() {
        let mut p = Params::default();
        p.tape.enabled = true;
        let link = p.audio_env().video.expect("VHS shares defects with audio");
        assert_eq!(link.defects.tracking_error, p.transport.tracking_error);
        assert!(link.head_switch_frac > 0.5 && link.head_switch_frac < 1.0);
        assert!(p.audio_env().rf.is_none(), "RF off: no reception noise");
        p.rf.enabled = true;
        p.rf.snow_ire = 7.0;
        assert_eq!(p.audio_env().rf.map(|r| r.snow_ire), Some(7.0));
        p.rf.enabled = false;
        p.tape.format = TapeFormat::Dv;
        assert!(p.audio_env().video.is_none(), "digital recording has its own error model");
        p.tape.format = TapeFormat::Vhs;
        p.tape.enabled = false;
        assert!(p.audio_env().video.is_none(), "no tape, no shared defects");
    }

    #[test]
    fn params_include_ld_in_serde_roundtrip() {
        let mut p = Params::default();
        p.ld.enabled = true;
        p.ld.disc.disc_type = rarvs_ld::LdDiscType::Clv;
        p.ld.defects.rot_areas = 2;
        let json = serde_json::to_string(&p).unwrap();
        let back: Params = serde_json::from_str(&json).unwrap();
        assert_eq!(back.ld, p.ld);
        assert!(json.contains("\"ld\""));
    }

    #[test]
    fn params_include_ced_in_serde_roundtrip() {
        let mut p = Params::default();
        p.ced.enabled = true;
        p.ced.disc.start_minutes = 42.0;
        p.ced.channel.audio = rarvs_ced::CedAudioCarriers::Stereo;
        let json = serde_json::to_string(&p).unwrap();
        let back: Params = serde_json::from_str(&json).unwrap();
        assert_eq!(back.ced, p.ced);
        assert!(json.contains("\"ced\""));
    }

    #[test]
    fn output_aspect_and_dvd_aspect_survive_serde() {
        let mut p = Params::default();
        p.output.screen_aspect = ScreenAspect::SixteenNine;
        p.output.aspect_mode = AspectMode::Fit;
        p.dvd.aspect = rarvs_dvdvideo::DvdAspect::SixteenNine;
        let json = serde_json::to_string(&p).unwrap();
        let back: Params = serde_json::from_str(&json).unwrap();
        assert_eq!(back.output.screen_aspect, ScreenAspect::SixteenNine);
        assert_eq!(back.output.aspect_mode, AspectMode::Fit);
        assert_eq!(back.dvd.aspect, rarvs_dvdvideo::DvdAspect::SixteenNine);
        assert!(json.contains("\"screen_aspect\":\"sixteen_nine\""));
        assert!(json.contains("\"aspect_mode\":\"fit\""));
    }

    #[test]
    fn source_fit_survives_serde() {
        let mut p = Params::default();
        p.source.fit = SourceFit::Contain;
        let json = serde_json::to_string(&p).unwrap();
        let back: Params = serde_json::from_str(&json).unwrap();
        assert_eq!(back.source.fit, SourceFit::Contain);
        assert!(json.contains("\"fit\":\"contain\""));
        // 古い設定 (source がない) は引き伸ばし
        let old: Params = serde_json::from_str("{\"seed\":1}").unwrap();
        assert_eq!(old.source.fit, SourceFit::Stretch);
        // 帯の設定がない古い設定は黒い帯
        let old: Params = serde_json::from_str(r#"{"source":{"fit":"contain"},"output":{"aspect_mode":"fit"}}"#).unwrap();
        assert_eq!((old.source.bars, old.output.bars), (BarParams::default(), BarParams::default()));
        assert_eq!(old.output.bars.color, BarColor([0; 3]));
        // EQ がない設定は無効のまま
        assert_eq!(old.tape.luma_eq, LumaEqParams::default());
        assert!(old.tape.luma_eq.cascade(14.318e6).sections().is_empty());
    }
}
