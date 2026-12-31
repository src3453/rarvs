//! OSD (オンスクリーン表示)。文字・ドット絵・メーターを描き、映像に重ねる。
//!
//! 映像方式には依存しない。画面の大きさ・画素の縦横比・更新の速さを [`Screen`] で渡せば、NTSC / PAL でも
//! ハイビジョンでも、同じ設定が同じ見た目になる (文字の大きさは画面の行数に合わせて整数倍になる)。
//!
//! 文字だけの表示 ([`Osd`]) はマークアップで記述する (書式は [`markup`] を参照)。
//! 文字・図柄・メーターを要素ごとに組み合わせる表示は [`scene`] にある。どちらも [`Overlay`] に描く。
//!
//! 要素とマークアップには、重ねる段 ([`OsdMode`](params::OsdMode)) がある。どの段で映像に重ねるかは、使う側が決める。
//! コンポジット信号への差し込みは `rarvs-composite` の `osd` にある。
//!
//! 再生・停止・巻き戻しなどに応じて表示を切り替えるときは、要素をページに分け、[`director`] に状態を知らせる。
//!
//! ```
//! use rarvs_osd::{Osd, Screen, params::OsdParams};
//! let mut osd = Osd::new(Screen::progressive(1920, 1080, (16, 9), 24.0));
//! let mut frame = rarvs_core::video::RgbFrame::new(1920, 1080);
//! if osd.update(&OsdParams { markup: "<pos=56,48>PLAY ▶".into(), ..Default::default() }, 0) {
//!     osd.burn_into_rgb(&mut frame, 1.0);
//! }
//! assert!(frame.data.iter().any(|&v| v > 200));
//! ```

pub mod cell;
pub mod director;
mod dots;
pub mod face;
mod jis;
pub mod markup;
pub mod overlay;
pub mod params;
pub mod scene;
pub mod screen;
#[cfg(feature = "script")]
pub mod script;
mod mmpx;
mod omniscale;
pub mod smooth;

use params::{OsdParams, OsdSmoothing};
use face::{Face, Mask};
use markup::{Context, Glyph};
pub use director::{Cue, Director, Playout, SharedDirector, Signals};
pub use overlay::Overlay;
pub use scene::{OsdScene, SceneInput};
pub use screen::Screen;
use smooth::Smoothing;
use std::collections::HashMap;
use std::sync::Arc;

/// OSD のオーバーレイ (乗算済みアルファの RGBA, 0..1) とその状態
pub struct Osd {
    screen: Screen,
    overlay: Overlay,
    /// 前回描画した表示リスト (変化がなければ描き直さない)
    last: Vec<Glyph>,
    face: Arc<Face>,
    /// 読み込み済みフォントの設定 (パス, 番号, ドット数, 補間, 倍率)
    face_key: Option<(String, u32, u32, OsdSmoothing, u32)>,
    face_error: Option<String>,
    /// 書体を固定する (`OsdParams` のフォント設定を無視する。デッキのメニュー表示用)
    fixed_face: bool,
    /// (文字, サイズ, 縦横の倍率) → (文字マスク, 縁取りマスク)
    cache: HashMap<(char, u32, [u32; 2]), Arc<(Mask, Mask)>>,
}

impl Osd {
    pub fn new(screen: impl Into<Screen>) -> Self {
        let screen = screen.into();
        Self {
            screen,
            overlay: Overlay::new(screen.width, screen.height),
            last: Vec::new(),
            face: Arc::new(Face::Builtin { pixel: screen.pixel }),
            face_key: None,
            face_error: None,
            fixed_face: false,
            cache: HashMap::new(),
        }
    }

    /// 書体を固定した OSD (デッキのメニュー表示用。内蔵のドットフォントを使う)
    pub fn with_vcr_face(screen: impl Into<Screen>) -> Self {
        let screen = screen.into();
        Self { face: Arc::new(face::vcr(screen.sample_aspect)), fixed_face: true, ..Self::new(screen) }
    }

    /// [`with_vcr_face`](Self::with_vcr_face) の書体で、かなと漢字も描けるようにするか
    pub fn set_kanji(&mut self, on: bool) {
        if on == matches!(*self.face, Face::Jis { .. }) {
            return;
        }
        let aspect = self.screen.sample_aspect;
        self.face = Arc::new(if on { face::vcr_kanji(aspect) } else { face::vcr(aspect) });
        self.cache.clear();
        self.last.clear();
    }
}

impl Osd {
    /// 表示内容を更新する。戻り値は何か描画すべきものがあるか。
    pub fn update(&mut self, p: &OsdParams, field_index: u64) -> bool {
        self.update_with(p, field_index, |_, _| {})
    }

    /// 文字 (背景の帯を含む) の外枠を、画面の端から `margin` (横, 縦) [画素] 離して置く。
    /// `at` は (横, 縦) の位置で、0 = 左・上、1 = 中央、2 = 右・下 (中央では余白は使わない)
    pub fn update_anchored(&mut self, p: &OsdParams, field_index: u64, at: (u8, u8), margin: (i32, i32)) -> bool {
        let aspect = self.screen.sample_aspect;
        self.update_with(p, field_index, |glyphs, (w, h)| {
            let pad = |g: &Glyph| 2 * g.style.size as i32;
            let place = |lo: Option<i32>, hi: Option<i32>, size: usize, at: u8, margin: i32| {
                let (lo, hi) = (lo.unwrap_or(0), hi.unwrap_or(0));
                match at {
                    0 => margin - lo,
                    1 => (size as i32 - (hi - lo)) / 2 - lo,
                    _ => size as i32 - margin - hi,
                }
            };
            let left = |g: &Glyph| g.x - g.spacing / 2;
            let side = |g: &Glyph| if g.style.bg.is_some() { markup::band_pad(g.style.size, aspect).0 } else { 0 };
            let dx = place(
                glyphs.iter().map(|g| left(g) - side(g)).min(),
                glyphs.iter().map(|g| left(g) + g.advance + side(g)).max(),
                w,
                at.0,
                margin.0,
            );
            let dy = place(
                glyphs.iter().map(|g| g.y - pad(g)).min(),
                glyphs.iter().map(|g| g.y + g.height + pad(g)).max(),
                h,
                at.1,
                margin.1,
            );
            for g in glyphs {
                g.x += dx;
                g.y += dy;
            }
        })
    }

    fn update_with(&mut self, p: &OsdParams, field_index: u64, arrange: impl FnOnce(&mut Vec<Glyph>, (usize, usize))) -> bool {
        let font_changed = self.update_face(p);
        let ctx = Context::on(&self.screen, &p.start_datetime, field_index);
        let style = markup::Style {
            stretch: markup::stretch(p.width, p.height),
            gap: markup::gap(p.letter_spacing),
            leading: markup::gap(p.line_spacing),
            ..markup::Style::plain(p.scale.clamp(1, 8) * self.screen.scale)
        };
        let mut glyphs = markup::layout_from(&p.markup, style, ctx.place(markup::ORIGIN), markup::Align::Left, &ctx, &*self.face);
        arrange(&mut glyphs, (self.overlay.w, self.overlay.h));
        glyphs.retain(|g| !g.style.blink || ctx.blink_on());
        if font_changed || glyphs != self.last || (self.overlay.is_empty() && !glyphs.is_empty()) {
            self.render(&glyphs);
            self.last = glyphs;
        }
        !self.overlay.is_empty()
    }

    /// 外部フォントの読み込みに失敗していればその理由 (内蔵フォントで代用中)
    pub fn font_error(&self) -> Option<&str> {
        self.face_error.as_deref()
    }

    /// `other` と同じフォントを使う。同じフォントファイルを 2 度読まないよう、読み込みは `other` に任せて共有する
    pub fn share_face(&mut self, other: &mut Osd, p: &OsdParams) {
        other.update_face(p);
        if self.face_key != other.face_key {
            self.face = other.face.clone();
            self.face_key = other.face_key.clone();
            self.face_error = other.face_error.clone();
            self.cache.clear();
            // 次の update で描き直す
            self.render(&[]);
            self.last.clear();
        }
    }

    /// フォント設定が変わっていれば読み直す
    fn update_face(&mut self, p: &OsdParams) -> bool {
        if self.fixed_face {
            return false;
        }
        let path = p.font.trim();
        let key = (path.to_string(), p.font_index, p.font_dots.min(64), p.smoothing, p.smoothing_scale);
        let smoothing = Smoothing::new(p.smoothing, p.smoothing_scale);
        if self.face_key.as_ref() == Some(&key) {
            return false;
        }
        let (face, error) = match face::open(path, key.1, key.2, &self.screen) {
            Ok(mut f) => {
                face::set_smoothing(&mut f, smoothing);
                (f, None)
            }
            Err(e) => (face::vcr(self.screen.sample_aspect), Some(e)),
        };
        (self.face, self.face_error) = (Arc::new(face), error);
        self.face_key = Some(key);
        self.cache.clear();
        true
    }

    fn glyph_masks(&mut self, ch: char, style: &markup::Style) -> Arc<(Mask, Mask)> {
        let face = &self.face;
        let (sx, sy) = style.stretch;
        // 縁取りは横 2 サンプル、縦 2 ライン (NTSC / PAL では 1 フィールドライン) 太らせる
        let (ex, ey) = self.screen.pixels(2);
        self.cache
            .entry((ch, style.size, [sx.to_bits(), sy.to_bits()]))
            .or_insert_with(|| {
                let m = face.mask_scaled(ch, style.size, style.stretch);
                let e = m.dilate(ex as usize, ey as usize);
                Arc::new((m, e))
            })
            .clone()
    }

    fn render(&mut self, glyphs: &[Glyph]) {
        self.overlay.clear();
        // 背景 → 影 → 縁取り → 文字 の順に重ねる
        for ([l, t, r, b], bg) in markup::bands(glyphs, self.screen.sample_aspect) {
            self.overlay.fill(l, t, r, b, bg);
        }
        let masks: Vec<_> = glyphs.iter().map(|g| self.glyph_masks(g.ch, &g.style)).collect();
        for (g, m) in glyphs.iter().zip(&masks) {
            if let Some(c) = g.style.shadow {
                let d = 2 * g.style.size as i32;
                let dx = (d as f32 * self.screen.pixel).round() as i32;
                self.overlay.blit(&m.0, g.x + dx, g.y + d, c);
            }
        }
        for (g, m) in glyphs.iter().zip(&masks) {
            if let Some(c) = g.style.edge {
                self.overlay.blit(&m.1, g.x, g.y, c);
            }
        }
        for (g, m) in glyphs.iter().zip(&masks) {
            self.overlay.blit(&m.0, g.x, g.y, g.style.color);
        }
    }
}

impl std::ops::Deref for Osd {
    type Target = Overlay;

    fn deref(&self) -> &Overlay {
        &self.overlay
    }
}
