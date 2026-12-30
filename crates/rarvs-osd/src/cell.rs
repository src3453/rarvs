//! 受信機の画面 (字幕・文字放送) の、升目に並べる文字の書体。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::Screen;
use crate::face::{self, Face, Mask};

/// 覚えておく字形の数。画面の大きさを変え続けても増えないように、超えたら捨てる
const CACHE: usize = 4096;

/// 文字, 升の幅・高さ・em の幅 (`f32` のビット列)
type Key = (char, [u32; 3]);

/// 選んだ書体と、描いた字形。受信機が自分の文字発生器で描くときは、書体を持たない
#[derive(Default)]
pub struct CellFont {
    /// 選んだ名前。まだ選んでいなければ None
    name: Option<String>,
    face: Option<Face>,
    glyphs: Mutex<HashMap<Key, Option<Arc<Mask>>>>,
}

impl std::fmt::Debug for CellFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("CellFont").field(&self.name).finish()
    }
}

impl CellFont {
    /// `name` は [`face::open`] と同じ。`rom` (受信機の文字発生器の名前) か、読めないフォントなら、文字発生器で描く
    pub fn open(name: &str, rom: &str) -> Self {
        // 升に合わせて描くので、画面の縦横比は使わない
        let screen = Screen::progressive(640, 480, (4, 3), 60.0);
        let face = if name == rom { None } else { face::open(name, 0, 0, &screen).ok() };
        // 5×7 ドットの字は、升に合わせて描く形では持っていない
        CellFont { name: Some(name.into()), face: face.filter(|f| !matches!(f, Face::Builtin { .. })), glyphs: Default::default() }
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// 半角の数字の送り [em]。文字発生器で描くなら None
    pub fn half_width(&self) -> Option<f32> {
        self.face.as_ref().map(Face::half_width)
    }

    /// 升に合わせた字形 ([`Face::fit`])。None なら文字発生器で描く
    pub fn glyph(&self, ch: char, w: f32, h: f32, em_w: f32) -> Option<Arc<Mask>> {
        let face = self.face.as_ref()?;
        let mut glyphs = self.glyphs.lock().unwrap();
        if glyphs.len() >= CACHE {
            glyphs.clear();
        }
        glyphs.entry((ch, [w, h, em_w].map(f32::to_bits))).or_insert_with(|| face.fit(ch, w, h, em_w).map(Arc::new)).clone()
    }
}
