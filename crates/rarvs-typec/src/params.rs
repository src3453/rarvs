use serde::{Deserialize, Serialize};

/// 1 インチ Type C の再生機の設定。搬送波・帯域・雑音・欠陥は、ほかのアナログフォーマットと同じテープの設定
/// (`TapeParams`) を使う
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TypeCParams {
    /// TBC (水平同期とカラーバーストで時間軸を直す)
    pub tbc: bool,
    /// TBC の補正範囲 [µs]
    pub tbc_range_us: f32,
    /// ベロシティ補正: ラインの中で変わる時間軸のずれも直す
    pub velocity_comp: bool,
    /// TBC の後に残る時間軸の揺れ (rms) [ns]。色相の揺れになる
    pub residual_ns: f32,
    /// シンクヘッド: 映像ヘッドがテープから離れる区間 (垂直帰線区間の約 10 ライン) も記録・再生する
    pub sync_head: bool,
}

impl Default for TypeCParams {
    fn default() -> Self {
        Self { tbc: true, tbc_range_us: 10.0, velocity_comp: true, residual_ns: 1.0, sync_head: false }
    }
}
