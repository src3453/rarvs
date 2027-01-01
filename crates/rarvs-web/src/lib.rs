//! Web 版のエンジン。デスクトップ版 (`src-tauri`) の画面を、ブラウザの中だけで動かす。
//!
//! 画面は Tauri のコマンドと同じ名前・同じ引数でこのエンジンを呼ぶ (`src/web`)。ブラウザの Web Worker が
//! [`Engine::step`] を繰り返し呼び、1 回で 1 フィールド (ハイビジョンの経路では 1 フレーム) 進める。
//! 動画の復号と符号化はブラウザに任せ、ここは届いた絵と音を処理する ([`Sound`] は書き出しの音声)。
//! プレビューの音声・GPU・録画・外部への送信はない。

// 経路の処理はデスクトップ版のものをそのまま使う
#[path = "../../../src-tauri/src/format.rs"]
mod format;
// 手元のテスト (wasm でないビルド) では、使わない処理スレッドも入る
#[allow(unused_imports, dead_code)]
#[path = "../../../src-tauri/src/muse.rs"]
mod muse;
#[path = "../../../src-tauri/src/levels.rs"]
mod levels;
#[path = "../../../src-tauri/src/osd.rs"]
mod osd;
#[path = "../../../src-tauri/src/route.rs"]
mod route;
#[path = "../../../src-tauri/src/scope.rs"]
mod scope;
#[path = "../../../src-tauri/src/still.rs"]
mod still;
#[path = "../../../src-tauri/src/syncview.rs"]
mod syncview;
#[path = "../../../src-tauri/src/wvhs.rs"]
mod wvhs;

mod camera;
mod command;
mod debuglog;
mod engine;
mod sound;

pub use engine::Engine;
pub use sound::Sound;

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::{Engine, Sound};
    use wasm_bindgen::prelude::*;

    /// JavaScript から呼ぶ窓口
    #[wasm_bindgen]
    pub struct WebEngine(Engine);

    #[wasm_bindgen]
    impl WebEngine {
        #[allow(clippy::new_without_default)]
        #[wasm_bindgen(constructor)]
        pub fn new() -> Self {
            std::panic::set_hook(Box::new(|info| wasm_bindgen::throw_str(&info.to_string())));
            Self(Engine::default())
        }

        /// JSON を返すコマンド
        pub fn invoke(&mut self, cmd: &str, args: &str) -> Result<String, String> {
            self.0.invoke(cmd, args)
        }

        /// バイト列を返すコマンド
        pub fn invoke_bytes(&mut self, cmd: &str, args: &str) -> Result<Vec<u8>, String> {
            self.0.invoke_bytes(cmd, args)
        }

        /// 1 回ぶん進める。新しい絵ができたら true ([`Self::frame`] で受け取る)
        pub fn step(&mut self) -> bool {
            self.0.step()
        }

        pub fn frame(&self) -> Vec<u8> {
            self.0.frame().to_vec()
        }

        /// 1 回ぶんの時間 [ms]
        pub fn period_ms(&self) -> f64 {
            self.0.period().as_secs_f64() * 1e3
        }

        /// カメラか動画の絵を縮小・拡大しておく大きさ [幅, 高さ]
        pub fn picture_size(&self, width: u32, height: u32) -> Vec<u32> {
            let (w, h) = self.0.picture_size((width as usize, height as usize));
            vec![w as u32, h as u32]
        }

        /// [`Self::picture_size`] の大きさにした絵 (RGBA)
        pub fn push_picture(&mut self, rgba: &[u8], width: u32, height: u32) {
            self.0.push_picture(rgba, (width as usize, height as usize));
        }

        pub fn open_camera(&mut self, name: String) {
            self.0.open_camera(name);
        }

        pub fn open_video(&mut self, name: String) {
            self.0.open_video(name);
        }

        /// 動画の再生状態。`mode` は画面の TapeMode、時刻は秒 (長さが分からなければ無限大か NaN)
        pub fn set_playback(&mut self, mode: &str, position: f64, duration: f64) {
            self.0.set_playback(mode, position, duration);
        }

        /// 次に進めるぶんの音声の左右のピーク (OSD のレベルメーター用)
        pub fn set_audio_levels(&mut self, left: f32, right: f32) {
            self.0.audio_levels = Some([left, right]);
        }

        /// 入力が終わった後、もう一度進めると最後の絵が出る
        pub fn delayed(&self) -> bool {
            self.0.delayed()
        }

        /// カメラが止まった
        pub fn camera_ended(&mut self) {
            self.0.camera_ended();
        }
    }

    /// 書き出しの音声
    #[wasm_bindgen]
    pub struct WebSound(Sound);

    #[wasm_bindgen]
    impl WebSound {
        /// `args` は `set_params` と同じ
        #[wasm_bindgen(constructor)]
        pub fn new(args: &str, sample_rate: u32) -> Result<Self, String> {
            Sound::new(args, sample_rate).map(Self)
        }

        /// 左右交互の音声を処理する。処理の遅れのぶん、初めは短く返る
        pub fn process(&mut self, samples: Vec<f32>) -> Vec<f32> {
            self.0.process(samples)
        }

        /// 処理の遅れで残っている音声
        pub fn finish(&mut self) -> Vec<f32> {
            self.0.finish()
        }

        /// `field` 番目 (ハイビジョンの経路ではフレーム) の左右のピーク
        pub fn levels(&self, field: u32) -> Vec<f32> {
            self.0.levels(field as u64).to_vec()
        }
    }
}
