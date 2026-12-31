//! 配信モード。部屋を歩かず、テレビの画面だけを映しておくための設定。
//!
//! 切り替えも設定も本体が持ち、つないでいる画面のすべてに同じものを送る。

use crate::library::Format;
use rarvs_tape::deck::TapeSpeed;
use serde::{Deserialize, Serialize};

/// 画面に収める範囲
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    /// テレビの画面だけ
    #[default]
    Screen,
    /// テレビの枠まで
    Set,
}

/// テープの劣化。どれも 0..100
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub wear: f32,
    pub noise: f32,
    pub shake: f32,
    pub fade: f32,
    /// トラッキングのずれ
    pub tracking: f32,
    pub format: Format,
    pub speed: TapeSpeed,
}

impl Default for Look {
    /// ほどほどに見たテープ
    fn default() -> Self {
        Self { wear: 25.0, noise: 16.0, shake: 15.0, fade: 20.0, tracking: 0.0, format: Format::Vhs, speed: TapeSpeed::Sp }
    }
}

/// `settings.json` の `stream`
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stream {
    pub on: bool,
    pub framing: Framing,
    /// 部屋の灯り
    pub lamp: bool,
    /// デッキとテレビの画面表示を出す
    pub osd: bool,
    /// デッキの動作音と、ブラウン管の高周波音を出す
    pub mechanism: bool,
    /// 終わりまで来たら、頭から繰り返す
    pub repeat: bool,
    /// `look` の劣化を付ける。切れば、テープにも入力にも付けない
    pub effect: bool,
    pub look: Look,
    /// ほかのアプリへ送る
    pub ndi: bool,
    pub spout: bool,
}

impl Default for Stream {
    fn default() -> Self {
        Self { on: false, framing: Framing::Screen, lamp: false, osd: true, mechanism: false, repeat: true, effect: true, look: Look::default(), ndi: false, spout: false }
    }
}

impl Stream {
    /// 画面から届いた値を、使える幅に収める
    pub fn clamped(mut self) -> Self {
        let l = &mut self.look;
        for v in [&mut l.wear, &mut l.noise, &mut l.shake, &mut l.fade, &mut l.tracking] {
            *v = v.clamp(0.0, 100.0);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_values_are_usual_and_wild_ones_are_clamped() {
        let s: Stream = serde_json::from_str(r#"{"on":true,"look":{"wear":900,"fade":-3}}"#).unwrap();
        let s = s.clamped();
        assert!(s.on && s.effect);
        assert_eq!((s.look.wear, s.look.fade, s.look.noise), (100.0, 0.0, Look::default().noise));
    }
}
