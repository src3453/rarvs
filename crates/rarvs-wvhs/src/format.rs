//! W-VHS HD モードの信号形式。
//!
//! 出典は 磯部ほか「家庭用ハイビジョン VTR『W-VHS』の技術開発」(テレビジョン学会技術報告 Vol.18 No.20, 1994)。
//! 論文に数値があるものは「論文」、ないものは「仮定」と書く。

/// 入力 (1125/60) のライン周波数 [Hz] (論文)
pub const HD_LINE_HZ: f32 = 33_750.0;
/// TCI 信号のライン周波数 [Hz]。NTSC と同じにしてテープ上の H 並びを保つ (論文)
pub const TCI_LINE_HZ: f32 = 15_750.0;
/// 入力の標本化周波数 = 896 f_H(HD) = 30.24 MHz。有効 768 画素 (論文)
pub const HD_SAMPLE_HZ: f32 = 896.0 * HD_LINE_HZ;
/// TCI のクロック = 1092 × 15.75 kHz = 17.199 MHz (論文)
pub const TCI_CLOCK_HZ: f32 = 1092.0 * TCI_LINE_HZ;
/// TCI 1 ラインのサンプル数
pub const TCI_LINE_SAMPLES: usize = 1092;

/// 1 フレームの有効ライン数。1125 本中 1032 本を抜き出す (論文)
pub const ACTIVE_LINES_PER_FRAME: usize = 1032;
/// 1 フィールドの有効ライン数
pub const ACTIVE_LINES_PER_FIELD: usize = ACTIVE_LINES_PER_FRAME / 2;
/// 1 チャンネル (トラック) あたりの有効ライン数。フィールドの奇数・偶数ラインで 2 分割する (論文)
pub const ACTIVE_LINES_PER_CHANNEL: usize = ACTIVE_LINES_PER_FIELD / 2;
/// 1 チャンネルの垂直ブランキングのライン数。論文は 4.5 ライン。半ラインは扱わず 4 ラインにする (仮定)
pub const VBLANK_LINES: usize = 4;
/// 1 チャンネル 1 フィールドのライン数
pub const CHANNEL_LINES: usize = VBLANK_LINES + ACTIVE_LINES_PER_CHANNEL;
/// 垂直ブランキングの中で CAL (チャンネル間のレベル補正の基準) を置くライン (位置は仮定)
pub const CAL_LINE: usize = 2;
/// 垂直ブランキングの中で DATA (128 ビット NRZ のタイムコード) を置くライン (位置は仮定)
pub const DATA_LINE: usize = 1;
/// DATA ラインのビット数 (論文: 128 ビット NRZ)
pub const DATA_BITS: usize = 128;

/// 輝度の水平画素数 (論文)
pub const Y_SAMPLES: usize = 768;
/// 色差の水平画素数 (HD モード, 線順次) (論文)
pub const C_SAMPLES: usize = 256;

/// デコード出力の大きさ (輝度の標本格子)
pub const DECODED_WIDTH: usize = Y_SAMPLES;
pub const DECODED_HEIGHT: usize = ACTIVE_LINES_PER_FRAME;

// --- TCI 1 ラインの区間 (サンプル位置)。順序 (色差 → 輝度) は論文 Fig.4、長さの割り振りは仮定 ---
/// 水平同期 (シンクチップ)
pub const SYNC: std::ops::Range<usize> = 0..36;
/// クランプ基準 (ブランキングレベル)
pub const CLAMP: std::ops::Range<usize> = 36..52;
/// 色差 (Pb または Pr) 256 サンプル
pub const C_START: usize = 52;
/// 色差と輝度の間のガード
pub const GUARD: usize = 4;
/// 輝度 768 サンプル
pub const Y_START: usize = C_START + C_SAMPLES + GUARD;
/// フロントポーチ
pub const FRONT_PORCH: usize = TCI_LINE_SAMPLES - Y_START - Y_SAMPLES;
const _: () = assert!(FRONT_PORCH == 12);

/// 輝度の時間軸圧縮比 = (768 / 30.24 MHz) / (768 / 17.199 MHz) ≈ 0.57 (論文の値と一致する)
pub const Y_COMPRESSION: f32 = TCI_CLOCK_HZ / HD_SAMPLE_HZ;

/// TCI 信号のレベル [%]。黒 0・白 100 の目盛り (FM 変調器の入力レベル)
pub mod level {
    pub const SYNC: f32 = -40.0;
    pub const BLANK: f32 = 0.0;
    pub const BLACK: f32 = 0.0;
    pub const WHITE: f32 = 100.0;
    /// 色差 0 のレベル。Pb, Pr ∈ [-0.5, 0.5] を 0..100 に置く (仮定)
    pub const C_ZERO: f32 = 50.0;
    pub const C_GAIN: f32 = 100.0;
    /// エンファシス後のクリップ: ホワイト 240 %、ダーク 110 % (論文)。ダークは黒から下へ 110 % と読む
    pub const WHITE_CLIP: f32 = 240.0;
    pub const DARK_CLIP: f32 = -110.0;
}

/// FM 搬送波 [Hz]: 8〜10.5 MHz (論文)。シンクチップを 8 MHz、白を 10.5 MHz に割り当てる (割り当ては仮定)
pub const FM_SYNC_HZ: f32 = 8.0e6;
pub const FM_WHITE_HZ: f32 = 10.5e6;

/// 水平メインエンファシス: T = 0.75 µs, X = 2.5 (論文)
pub const H_EMPH_T: f32 = 0.75e-6;
pub const H_EMPH_X: f32 = 2.5;

/// ドラム φ62 mm, 1800 rpm の書き込み速度 [m/s] (論文: 5.8 m/s)
pub const WRITING_SPEED: f32 = 5.8;

/// 2 トラックのどちらか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Track {
    /// フィールド内の奇数ライン (1, 3, 5, …番目) と Pb (論文 Fig.3 SUB VIDEO)
    Sub = 0,
    /// フィールド内の偶数ライン (2, 4, 6, …番目) と Pr (論文 Fig.3 MAIN VIDEO)
    Main = 1,
}

impl Track {
    pub const BOTH: [Track; 2] = [Track::Sub, Track::Main];

    /// フィールド内の行 `row` (0 始まり) を運ぶトラック。0 始まりの偶数行が 1 始まりの奇数ライン
    pub fn of_row(row: usize) -> Track {
        if row.is_multiple_of(2) { Track::Sub } else { Track::Main }
    }

    /// このトラックの `i` 番目の有効ラインが運ぶフィールド内の行
    pub fn row(self, i: usize) -> usize {
        2 * i + self as usize
    }
}
