use serde::{Deserialize, Serialize};

/// DV / Digital8 (IEC 61834, 25 Mbps) テープの記録とエラー。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DvParams {
    /// 動きのあるブロックを 2-4-8 DCT (フィールドの和と差) で符号化する
    pub dct_248: bool,
    /// 符号量の倍率 (1 = 規格どおりの 25 Mbps)。下げると複雑な絵柄の周りのブロックノイズが目立つ
    pub bitrate_scale: f32,
    /// マクロブロック (DIF ブロック) ごとの読み取りエラーの確率 [1/フレーム]
    pub error_rate: f32,
    /// ドロップアウト (テープの傷などで読めない区間。検出して修整される) の頻度 [回/秒]
    pub burst_rate: f32,
    /// ドロップアウト 1 回の平均の長さ [5 マクロブロック]
    pub burst_length: f32,
    /// バーストノイズ (データ化け) の頻度 [回/秒]
    pub noise_rate: f32,
    /// バーストノイズ 1 回の平均の長さ [マクロブロック]。読み取り順に続き、トラックをまたぐこともある
    pub noise_length: f32,
    /// バーストノイズの区間内のバイト誤り率 (0..1)
    pub noise_density: f32,
    /// 誤り訂正 (内符号)。マクロブロックごとに数バイトまでの誤りは直し、それ以上は検出して修整に回す。
    /// オフだと誤りはすべて化けたまま復号される
    pub ecc: bool,
    /// 訂正しきれない誤りを検出し損ねる確率 (化けたまま復号される)
    pub ecc_miss: f32,
    /// ヘッドの目詰まりの頻度 [回/分]。片方なら 1 本おきのトラック、両方なら全体が読めない
    pub head_clog_rate: f32,
    /// 目詰まり 1 回の平均の長さ [フレーム]
    pub head_clog_frames: f32,
    /// トラック端の読み取り不良 (ヘッドの汚れや当たりのずれ)。読めない幅の平均 [トラックに対する割合]。
    /// 画面の左端が広く、右端が狭く崩れる
    pub edge_loss: f32,
    /// エラー修整 (読めないブロックを前のフレームで埋める)。オフだと壊れたブロックがそのまま出る
    pub concealment: bool,
}

impl Default for DvParams {
    fn default() -> Self {
        Self {
            dct_248: true,
            bitrate_scale: 1.0,
            error_rate: 0.0,
            burst_rate: 0.0,
            burst_length: 4.0,
            noise_rate: 0.0,
            noise_length: 20.0,
            noise_density: 0.05,
            ecc: true,
            ecc_miss: 0.0,
            head_clog_rate: 0.0,
            head_clog_frames: 8.0,
            edge_loss: 0.0,
            concealment: true,
        }
    }
}
