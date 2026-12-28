//! 信号経路効果の設定 (RF / TBC / デジタルキャプチャ / インターレース解除 / 音声)。
//!
//! `rarvs-ntsc` の `Params` がこれらの型を埋め込む。JSON 表現は型の所有者が変わっても同じ。

use serde::{Deserialize, Serialize};

/// タイムベースコレクタ (TBC)。再生信号をデジタル化し、ラインごとに水平同期を検出して
/// 基準のクロックで読み出し直すことで、ジッタ・スキュー・ヘッド切替の曲がりを取り除く。
/// 同期を検出できない・誤検出したラインは補正を誤り、横ずれ (TBC エラー) として残る
/// (同期を作り直すので受像機の AFC ではもう直せない)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TbcParams {
    pub enabled: bool,
    /// 補正できる範囲 (ラインメモリの余裕) [±サンプル]。超えた分はそのまま残る
    pub window_samples: f32,
    /// 同期を探すゲートの幅 [±サンプル]。前のラインの同期位置からこれ以上離れた同期は無視する
    pub gate_samples: f32,
    /// 同期を見失ってからゲートを開いて再捕捉するまでのライン数 (それまでは前の補正量を保持)
    pub reacquire_lines: u32,
    /// 書き込みクロックがゲート内の同期のずれに追従する割合 (1 = ラインごとに同期の位置へ合わせる、小さいほど遅い AFC)
    pub loop_gain: f32,
    /// 同期の誤検出 (ノイズで誤トリガ) の確率 [1/ライン]
    pub error_rate: f32,
    /// 補正後に残る書き込みクロックのジッタ (rms) [サンプル]
    pub residual_samples: f32,
    /// A/D 変換の量子化ビット数 (0 で量子化しない)
    pub bits: u32,
    /// 同期・ブランキングを作り直す (オフだと元の同期をそのまま通す)
    pub regenerate_sync: bool,
}

impl Default for TbcParams {
    fn default() -> Self {
        Self {
            enabled: false,
            window_samples: 30.0,
            gate_samples: 8.0,
            reacquire_lines: 2,
            loop_gain: 1.0,
            error_rate: 0.0,
            residual_samples: 0.03,
            bits: 8,
            regenerate_sync: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Deinterlace {
    /// 2 フィールドを交互に織り込む (インターレースのまま)
    #[default]
    Weave,
    /// 現フィールドのラインを 2 倍に引き伸ばす
    Bob,
    /// 片方 (even / odd) のフィールドだけを 2 倍に引き伸ばす (縦解像度半分・フレームレート半分)
    SingleField,
    /// 隣接するフィールドラインを平均して補間
    Blend,
    /// 静止部は前フィールドを使い、動き部は空間補間
    MotionAdaptiveBlend,
    /// 時間方向の動き検出とエッジ方向の空間補間
    Yadif,
    /// 動き補償と時間・空間補間を組み合わせる高品質モード
    Qtgmc,
}

/// フィールドのライン位置 (0 始まりの偶数行 / 奇数行)
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldParity {
    #[default]
    Even,
    Odd,
}

/// 方式別のインターレース解除調整値。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeinterlaceParams {
    /// Weave の前フィールド保持率 [%]
    pub weave_temporal_weight_pct: f32,
    /// Bob の隣接ライン補間量 [%]
    pub bob_blend_pct: f32,
    /// 片フィールド表示で使うフィールド
    pub single_field_parity: FieldParity,
    /// Blending の隣接ライン平均量 [%]
    pub blend_strength_pct: f32,
    /// 動き適応 Blending の動き判定しきい値 (8-bit 輝度差)
    pub motion_adaptive_threshold: f32,
    /// 動き適応 Blending の動き部分の隣接ライン平均量 [%]
    pub motion_adaptive_blend_pct: f32,
    /// Yadif の動き判定しきい値 (8-bit 輝度差)
    pub yadif_motion_threshold: f32,
    /// Yadif の水平方向のエッジ探索半径 [px]
    pub yadif_search_radius: u32,
    /// Yadif の静止部における時間方向の混合量 [%]
    pub yadif_temporal_weight_pct: f32,
    /// QTGMC 風実装の動き探索ブロック幅 [px] (高さは半分)
    pub qtgmc_block_size: u32,
    /// QTGMC 風実装の動き探索半径 [px / field line]
    pub qtgmc_search_radius: u32,
    /// QTGMC 風実装の動き補償フレーム混合量 [%]
    pub qtgmc_temporal_weight_pct: f32,
    /// QTGMC 風実装のエッジ強調量 [%]
    pub qtgmc_sharpness_pct: f32,
}

impl Default for DeinterlaceParams {
    fn default() -> Self {
        Self {
            weave_temporal_weight_pct: 100.0,
            bob_blend_pct: 0.0,
            single_field_parity: FieldParity::Even,
            blend_strength_pct: 100.0,
            motion_adaptive_threshold: 10.0,
            motion_adaptive_blend_pct: 100.0,
            yadif_motion_threshold: 10.0,
            yadif_search_radius: 3,
            yadif_temporal_weight_pct: 100.0,
            qtgmc_block_size: 16,
            qtgmc_search_radius: 2,
            qtgmc_temporal_weight_pct: 88.0,
            qtgmc_sharpness_pct: 12.0,
        }
    }
}

/// RF 接続 (チューナ経由) をパイプラインのどこに入れるか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RfPlacement {
    /// テープの前: 放送を受信して録画した (受信時の劣化ごとテープに記録される)
    #[default]
    BeforeTape,
    /// テープの後: デッキの RF 出力をテレビのアンテナ端子で受けた
    AfterTape,
    /// 両方: 放送を録画し、さらにデッキから RF でテレビに入れた (雑音は独立)
    Both,
}

impl RfPlacement {
    pub fn before_tape(self) -> bool {
        matches!(self, Self::BeforeTape | Self::Both)
    }

    pub fn after_tape(self) -> bool {
        matches!(self, Self::AfterTape | Self::Both)
    }
}

/// チューナの AGC (自動利得制御) が受信レベルを何で測るか
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgcMode {
    /// キード AGC: 同期先端の振幅を測る (絵柄に左右されない。一般的なテレビ)
    #[default]
    Keyed,
    /// ピーク AGC: 包絡線の最大値を追う (速いアタック・遅いリリース。雑音のピークで利得が下がる)
    Peak,
    /// 平均値 AGC: 包絡線の平均を測る (負変調なので暗い絵ほど利得が下がり、APL で明るさが揺れる)
    Average,
    /// 固定利得 (AGC なし): 受信レベルの変化がそのままコントラスト・同期の深さに出る
    Manual,
}

/// RF 接続 (VCR の RF モジュレータ → テレビ、または放送受信) のチューナ経由の劣化
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RfParams {
    pub enabled: bool,
    /// どこで RF を通すか (放送受信 / デッキ→テレビ / 両方)
    pub placement: RfPlacement,
    /// 受信ノイズ (スノー) の rms [IRE]
    pub snow_ire: f32,
    /// ゴースト (反射波) の遅延 [µs]
    pub ghost_delay_us: f32,
    /// ゴーストの強さ (負なら反転ゴースト)
    pub ghost_gain: f32,
    /// ビート妨害 (斜め縞) の振幅 [IRE]
    pub interference_ire: f32,
    /// ビート妨害の周波数 [MHz]
    pub interference_mhz: f32,
    /// 音声搬送波が映像に漏れる量 (920 kHz ビート / 音声連動の縞)
    pub sound_beat: f32,
    /// 受信レベルと AGC を模擬する (負変調の包絡線で扱う)。オフなら利得は常に理想
    pub agc_enabled: bool,
    /// AGC の検波方式
    pub agc_mode: AgcMode,
    /// AGC ループの時定数 [ms] (ピーク AGC ではリリース側。アタックはその 1/20)
    pub agc_time_ms: f32,
    /// AGC が利得を変えられる幅 (±) [dB]。超えると弱電界で暗く・強電界で利得が下がりきらない
    pub agc_range_db: f32,
    /// AGC の基準のずれ [dB] (+ でコントラスト過大・同期が深く、- でコントラスト不足・同期が浅い)
    pub agc_offset_db: f32,
    /// 受信レベル (標準からの差) [dB]。下げるほどスノー・妨害が相対的に増える
    pub signal_db: f32,
    /// フロントエンドが歪み始める受信レベル [dB]。超えると同期先端・黒側が圧縮される
    pub overload_db: f32,
    /// フラッター (飛行機の反射などによる受信レベルの揺れ) の深さ [dB]
    pub flutter_db: f32,
    /// フラッターの周波数 [Hz] (ドップラーでゆっくり変わる)
    pub flutter_hz: f32,
}

impl Default for RfParams {
    fn default() -> Self {
        Self {
            enabled: false,
            placement: RfPlacement::BeforeTape,
            snow_ire: 3.0,
            ghost_delay_us: 1.2,
            ghost_gain: 0.12,
            interference_ire: 0.0,
            interference_mhz: 2.7,
            sound_beat: 0.0,
            agc_enabled: false,
            agc_mode: AgcMode::Keyed,
            agc_time_ms: 10.0,
            agc_range_db: 40.0,
            agc_offset_db: 0.0,
            signal_db: 0.0,
            overload_db: 12.0,
            flutter_db: 0.0,
            flutter_hz: 3.0,
        }
    }
}

/// キャプチャ時のレベル (ビデオレンジ/フルレンジ) の扱い
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CaptureLevels {
    /// 正しく変換
    #[default]
    Correct,
    /// 16-235 をフルレンジとして表示 (黒が浮いて白がくすむ)
    WashedOut,
    /// フルレンジを 16-235 として表示 (黒つぶれ・白飛び)
    Crushed,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChromaSubsampling {
    #[serde(rename = "444")]
    S444,
    #[serde(rename = "422")]
    S422,
    /// MPEG-2 / DVD / 多くの USB キャプチャ
    #[default]
    #[serde(rename = "420")]
    S420,
    /// NTSC DV
    #[serde(rename = "411")]
    S411,
}

/// キャプチャの圧縮方式
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CaptureCodec {
    /// MPEG-2: 8×8 DCT と動き補償。DVD レコーダー、2000 年代のキャプチャボード
    #[default]
    Mpeg2,
    /// Motion JPEG: フレームごとに独立した JPEG。初期のキャプチャボード、安価な USB キャプチャ
    Mjpeg,
    /// H.264: イントラ予測とデブロッキング。現在のキャプチャ機器と動画サイト
    H264,
    /// VP9: 64×64 までの可変ブロックと 32 点変換。動画サイト
    Vp9,
    /// AV1: VP9 に細かい方向予測・64 点変換・CDEF を加えたもの
    Av1,
}

/// デジタルキャプチャ (アナログキャプチャボード → エンコーダ)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CaptureParams {
    pub enabled: bool,
    pub levels: CaptureLevels,
    pub chroma_subsampling: ChromaSubsampling,
    /// 圧縮を行う
    pub codec: bool,
    /// 圧縮方式
    pub codec_type: CaptureCodec,
    /// 目標ビットレート [kbps] (29.97 fps 換算)
    pub bitrate_kbps: f32,
    /// GOP 長 (I フレーム間隔) [フレーム]。Motion JPEG では使わない
    pub gop: u32,
    /// 動き探索範囲 [画素] (0 で動き補償なし)。Motion JPEG では使わない
    pub motion_search: u32,
    /// レート制御の追従の速さ (0..1)。大きいほど画質が「呼吸」する
    pub rate_control: f32,
    /// コマ落ち (前フレームの繰り返し) の確率
    pub frame_drop_rate: f32,
    /// ADC の量子化ビット数 (8 が普通)
    pub adc_bits: u32,
}

impl Default for CaptureParams {
    fn default() -> Self {
        Self {
            enabled: false,
            levels: CaptureLevels::Correct,
            chroma_subsampling: ChromaSubsampling::S420,
            codec: true,
            codec_type: CaptureCodec::Mpeg2,
            bitrate_kbps: 4000.0,
            gop: 15,
            motion_search: 7,
            rate_control: 0.5,
            frame_drop_rate: 0.0,
            adc_bits: 8,
        }
    }
}

/// ヒス (テープ雑音) の色。リニアトラックのノイズ生成に使う
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HissColor {
    /// 白色雑音: 全帯域で平坦 (「シャー」)
    White,
    /// ピンク雑音: 1/f (「サー」)。テープヒスの標準的な色
    #[default]
    Pink,
    /// ブラウン雑音: 1/f²。低域が重い (「ゴー」)
    Brown,
}

/// 音声トラックの方式
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    /// 固定ヘッドによるリニア (ノーマル) 音声トラック: 狭帯域・ヒス・ワウフラッタ。
    /// 左右は別々のトラックとして処理する (モノラルは `mono` で指定)
    #[default]
    Linear,
    /// 回転ヘッドによる Hi-Fi (FM 深層記録) 音声: ステレオ・広帯域だがヘッド切替バズが出る
    Hifi,
    /// デジタル音声 (DV・DVD など): 少しずつは劣化せず、誤り訂正しきれなかったフレームだけが
    /// 無音・繰り返し・復号ノイズになる。アナログ用のパラメータは使わない
    Digital,
}

/// 音声の劣化 (テープ → 再生機 → キャプチャ)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioParams {
    pub enabled: bool,
    pub mode: AudioMode,
    /// 映像と同じテープの欠陥を共有する。映像のトラッキングずれ・しわ・ドロップアウト・ワウ・ヘッド切替が
    /// 同じ時刻に音声にも出る (Hi-Fi は搬送波の低下、リニアはこもりとレベル低下)。
    /// 音声だけの乱数のドロップアウト (`dropout_rate`) は使わない。映像のテープを通さないときは無効
    pub video_sync: bool,
    /// RF (放送受信・RF 接続) を通すとき、受信レベルに連動した FM 音声のノイズを足す。
    /// 映像のスノーと同じ C/N から FM 検波後の S/N を求め (三角雑音・ディエンファシス)、
    /// 弱電界・フラッターで C/N が閾値を割るとパチパチというクリックが出る
    pub rf_sync: bool,

    // --- テープ ---
    /// リニアトラックの低域カットオフ [Hz]
    pub low_cut_hz: f32,
    /// リニアトラックの録音・再生アンプの高域カットオフ [Hz]。速度・スペーシングによるヘッドの損失は別に掛かる
    pub high_cut_hz: f32,
    /// リニアトラックのテープ速度 (SP に対する比。LP = 0.5、EP = 1/3)。
    /// 再生 EQ は SP 用のままなので、遅くするとスペーシング・ギャップの損失で高域が落ちる
    pub tape_speed: f32,
    /// 音声ヘッドのギャップ長 [µm]。波長がこれと等しくなる周波数 (= 速度 / ギャップ) でヌルになる
    pub head_gap_um: f32,
    /// 音声ヘッドとテープの余分な間隔 [µm] (ヘッドの汚れ・テープの摩耗)
    pub head_spacing_um: f32,
    /// 交流バイアスの記録磁界 [保磁力 Hc の倍数] (磁性体モデルが J-A のとき)。
    /// 2 前後でほぼ直線、少ないと小音量がデッドゾーンで歪み大音量で早く飽和、多いと感度が落ちる
    pub bias_level: f32,
    /// テープヒス [dBFS]
    pub hiss_db: f32,
    /// ヒスの色 (ホワイト / ピンク / ブラウン)
    pub hiss_color: HissColor,
    /// テープの温かみ (0..1)。非対称な飽和で偶数・奇数倍音を足し、低域のうねりと合わせて
    /// 硬いデジタル的な音を丸める (ChowTapeModel などの saturation に相当)
    pub warmth: f32,
    /// 録音レベル (テープ飽和へのドライブ) [dB]
    pub drive_db: f32,
    /// ワウ (遅い速度変動) [%]
    pub wow_pct: f32,
    /// フラッタ (速い速度変動) [%]
    pub flutter_pct: f32,
    /// ドロップアウト (音がこもって痩せる) [回/秒]
    pub dropout_rate: f32,
    /// Hi-Fi のヘッド切替バズ (トラッキングずれでも増える)
    pub hifi_buzz: f32,
    /// Hi-Fi FM 音声の RF 雑音 (搬送波に乗る白色雑音) の rms [dBFS]。
    /// コンパンダを切ったときの復調後のヒス rms にほぼ一致する
    pub hifi_rf_noise_db: f32,
    /// Hi-Fi FM 音声のプリエンファシス時定数 [µs] (記録で高域を上げ、再生で戻す)
    pub hifi_preemphasis_us: f32,
    /// Hi-Fi FM 音声の周波数偏移 [kHz]。小さいほど早く歪み、大きいほど余裕がある
    pub hifi_deviation_khz: f32,
    /// Hi-Fi FM 音声のコンパンダの強さ (0 = なし、1 = 2:1)。ノイズの浮き沈みとダイナミクス圧縮
    pub hifi_compand: f32,

    // --- 周辺機器 ---
    /// 電源ハム (グラウンドループ) [dBFS]
    pub hum_db: f32,
    /// 電源周波数 [Hz]
    pub hum_hz: f32,
    /// AGC (自動録音レベル) の強さ (0..1)。ポンピングと無音部のノイズ持ち上げ
    pub agc: f32,
    /// キャプチャ ADC のサンプリング周波数 [Hz]
    pub sample_rate_hz: f32,
    /// キャプチャ ADC の量子化ビット数
    pub bits: u32,
    /// モノラルにする
    pub mono: bool,

    // --- デジタル音声 (mode = Digital) ---
    /// IMA ADPCM (4 bit) で圧縮・復号する。ADC のサンプリング周波数・ビット数の後に掛かる
    pub digital_adpcm: bool,
    /// ADPCM の 1 サンプルあたりの符号長 [bit] (3 または 4)
    pub digital_adpcm_bits: u32,
    /// 訂正しきれない誤りの頻度 [回/秒]
    pub digital_error_rate: f32,
    /// 1 回の誤りが続く時間の平均 [ms]
    pub digital_burst_ms: f32,
    /// 音声フレームの長さ [ms] (誤りはこの単位で始まり、終わる)
    pub digital_frame_ms: f32,
    /// 誤りの種類の重み: フレームを捨てて無音になる
    pub digital_mute: f32,
    /// 誤りの種類の重み: 直前の音を繰り返す
    pub digital_repeat: f32,
    /// 誤りの種類の重み: 復号に失敗してノイズになる
    pub digital_noise: f32,
    /// 書き出し時の AAC ビットレート [kbps] (低いほど圧縮ノイズ)
    pub codec_kbps: u32,
}

impl Default for AudioParams {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: AudioMode::Linear,
            video_sync: true,
            rf_sync: true,
            low_cut_hz: 80.0,
            high_cut_hz: 10000.0,
            tape_speed: 1.0,
            head_gap_um: 1.0,
            head_spacing_um: 0.0,
            bias_level: 2.0,
            hiss_db: -52.0,
            hiss_color: HissColor::Pink,
            warmth: 0.35,
            drive_db: 0.0,
            wow_pct: 0.12,
            flutter_pct: 0.08,
            dropout_rate: 0.05,
            hifi_buzz: 0.1,
            hifi_rf_noise_db: -77.0,
            hifi_preemphasis_us: 50.0,
            hifi_deviation_khz: 150.0,
            hifi_compand: 1.0,
            hum_db: -90.0,
            hum_hz: 60.0,
            agc: 0.0,
            sample_rate_hz: 48000.0,
            bits: 16,
            mono: false,
            digital_adpcm: false,
            digital_adpcm_bits: 4,
            digital_error_rate: 0.4,
            digital_burst_ms: 90.0,
            digital_frame_ms: 32.0,
            digital_mute: 1.0,
            digital_repeat: 1.0,
            digital_noise: 0.6,
            codec_kbps: 192,
        }
    }
}
