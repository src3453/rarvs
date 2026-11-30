use crate::{DvdOutput, DvdVideoCodec};
use serde::{Deserialize, Serialize};

/// ディスクの画面の縦横比 (MPEG の sequence header の aspect_ratio_information に相当)。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DvdAspect {
    /// 4:3 (通常の DVD)
    #[default]
    FourThree,
    /// 16:9 アナモルフィック (横に圧縮して記録し、16:9 テレビで引き伸ばす)
    SixteenNine,
}

impl DvdAspect {
    pub const fn ratio(self) -> (u32, u32) {
        match self {
            Self::FourThree => (4, 3),
            Self::SixteenNine => (16, 9),
        }
    }
}

/// 映像のレート制御方法。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DvdRateMode {
    /// 目標ビットレートに追従する (DVD-Video の規格に沿う)
    #[default]
    Bitrate,
    /// 量子化スケール Q を直接指定する (固定 Q、DVD-Video の規格外)
    FixedQ,
}

/// DVD-Video の記録 (MPEG-2) と再生 (ディスクの読み取り・デコード・プレイヤー出力)。
///
/// ビットレート・GOP・量子化は実際の MPEG-2 ビットストリームに反映される。
/// DVD-Video の上限は 9.8 Mbps (映像)。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DvdVideoParams {
    /// DVD プレイヤーの経路を通す (MUSE / W-VHS が有効ならそちらが優先)
    pub enabled: bool,
    /// プレイヤーから受像機への接続
    pub output: DvdOutput,
    /// 映像コーデック。MPEG-1 は 352×240/288 (DVD-Video の MPEG-1 モード)
    pub video: DvdVideoCodec,
    /// ディスクの画面の縦横比。16:9 はアナモルフィック記録で、表示側で引き伸ばす
    pub aspect: DvdAspect,
    /// 映像の目標ビットレート [kbps]。DVD-Video の上限は 9800
    pub bitrate_kbps: f32,
    /// レート制御方法。固定 Q は規格外
    pub rate_mode: DvdRateMode,
    /// 固定 Q モードの量子化スケール (1..=31)。小さいほど高画質・大符号量
    pub q: u32,
    /// GOP 長 [フレーム] (I フレームの間隔)。DVD-Video は 15 前後が普通
    pub gop_frames: u32,
    /// P フレームの動き探索範囲 [画素]
    pub motion_search: u32,
    /// アンカーフレーム間に挟む B フレームの枚数 (0 = I/P のみ)
    pub b_frames: u32,
    /// フィールド動き補償 (インターレースのフィールド単位の動き)。フレーム予測も併用する
    pub field_motion: bool,
    /// レート制御の追従 (0 = 遅い、1 = 速い)。低いほど画質が呼吸する
    pub rate_control: f32,

    /// ディスクのランダムな読み取り誤りの頻度 [回/秒] (ECC で直る程度の小さい誤り)
    pub read_error_rate: f32,
    /// 傷・指紋などによるバースト誤りの頻度 [回/秒]
    pub scratch_rate: f32,
    /// バースト誤り 1 回の平均の長さ [バイト]
    pub scratch_length: f32,
    /// バースト誤りの区間内のバイト誤り率 (0..1)
    pub scratch_density: f32,
    /// 誤り訂正 (DVD の PI/PO) を行う。短い誤りは直り、長い誤りは検出して修整に回る
    pub ecc: bool,
    /// 訂正しきれない誤りを検出し損ねる確率 (化けたデータがそのまま復号される)
    pub ecc_miss: f32,
    /// デコーダのエラー修整 (読めないマクロブロックを前のフレームで埋める)
    pub concealment: bool,

    /// プレイヤーの映像 DAC のビット数 (8 = 通常、10 = 高級機)
    pub dac_bits: u8,
    /// プレイヤーの色差アップサンプリングを補間する (オフなら最近傍)
    pub chroma_interpolation: bool,
    /// 画素単位の重い処理 (RGB→YUV・プレイヤー出力・動き探索) を GPU で行う
    pub gpu: bool,
}

impl DvdVideoParams {
    /// 固定 Q モードなら、その Q を返す
    pub fn fixed_q(&self) -> Option<u32> {
        (self.rate_mode == DvdRateMode::FixedQ).then(|| self.q.clamp(1, 31))
    }
}

impl From<&DvdVideoParams> for rarvs_mpeg2::EncodeParams {
    fn from(p: &DvdVideoParams) -> Self {
        Self {
            bitrate_kbps: p.bitrate_kbps,
            gop_frames: p.gop_frames,
            motion_search: p.motion_search,
            b_frames: p.b_frames,
            field_motion: p.field_motion,
            rate_control: p.rate_control,
            fixed_q: p.fixed_q(),
        }
    }
}

impl Default for DvdVideoParams {
    fn default() -> Self {
        Self {
            enabled: false,
            output: DvdOutput::Composite,
            video: DvdVideoCodec::Mpeg2,
            aspect: DvdAspect::FourThree,
            bitrate_kbps: 6000.0,
            rate_mode: DvdRateMode::Bitrate,
            q: 6,
            gop_frames: 15,
            motion_search: 12,
            b_frames: 0,
            field_motion: false,
            rate_control: 0.5,
            read_error_rate: 0.0,
            scratch_rate: 0.0,
            scratch_length: 48.0,
            scratch_density: 0.15,
            ecc: true,
            ecc_miss: 0.05,
            concealment: true,
            dac_bits: 8,
            chroma_interpolation: true,
            gpu: false,
        }
    }
}
