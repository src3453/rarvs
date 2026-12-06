//! 任意の信号経路効果: RF 接続・TBC・デジタルキャプチャ・インターレース解除・音声。
//!
//! コンポジット信号バッファ (`rarvs_composite::field::Field`) と画像バッファ
//! (`rarvs_core::video`) だけを受け取り、テレビ方式の符号化・復号には依存しない。
//! 各効果の設定は [`params`] が所有し、`rarvs-ntsc` の `Params` はそれらを埋め込む。

pub mod audio;
pub mod capture;
pub mod deinterlace;
pub mod digital_audio;
pub mod params;
pub mod rf;
pub mod tbc;
