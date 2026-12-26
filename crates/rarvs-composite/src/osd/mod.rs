//! OSD (オンスクリーン表示) のシミュレーション。
//!
//! 文字だけの表示 ([`Osd`]) はマークアップで記述する (書式は [`markup`] を参照)。
//! 文字・図柄・メーターを要素ごとに組み合わせる表示は [`scene`] にある。合成先は主に 2 通り:
//!
//! - [`OsdMode::Tape`](crate::params::OsdMode::Tape): エンコード前の RGB 画像に焼き込む。カメラの日付表示のように
//!   テープに記録された文字を再現し、テープの劣化 (にじみ・ノイズ・ジッタ) を一緒に受ける。
//! - [`OsdMode::Composite`](crate::params::OsdMode::Composite): テープ再生・TBC 後のコンポジット信号に挿入する。
//!   同期分離で得たタイミングに文字発生器を同期させ、映像ミキサーで出力へ重ねる VCR の OSD を再現する。
//!   文字自体はテープ処理を受けないが、後段の RF・復調処理を受け、同期に残るジッタで位置も揺れる。

mod dots;
pub mod face;
pub(crate) use rarvs_core::font;
pub mod markup;
pub mod overlay;
pub mod scene;
mod mmpx;
mod omniscale;
pub mod smooth;

use crate::params::{OsdParams, OsdSmoothing};
use crate::timing::*;
use face::{Face, Mask};
use markup::{Context, Glyph};
pub use overlay::Overlay;
pub use scene::{OsdScene, SceneInput};
use smooth::Smoothing;
use std::collections::HashMap;
use std::sync::Arc;

/// OSD のオーバーレイ (乗算済みアルファの RGBA, 0..1) とその状態
pub struct Osd {
    std: &'static Standard,
    overlay: Overlay,
    /// 前回描画した表示リスト (変化がなければ描き直さない)
    last: Vec<Glyph>,
    face: Arc<Face>,
    /// 読み込み済みフォントの設定 (パス, 番号, ドット数, 補間, 倍率)
    face_key: Option<(String, u32, u32, OsdSmoothing, u32)>,
    face_error: Option<String>,
    /// 書体を固定する (`OsdParams` のフォント設定を無視する。デッキのメニュー表示用)
    fixed_face: bool,
    /// (文字, サイズ) → (文字マスク, 縁取りマスク)
    cache: HashMap<(char, u32), Arc<(Mask, Mask)>>,
}

impl Default for Osd {
    fn default() -> Self {
        Self::new(&NTSC)
    }
}

impl Osd {
    pub fn new(std: &'static Standard) -> Self {
        Self {
            std,
            overlay: Overlay::new(std),
            last: Vec::new(),
            face: Arc::new(Face::Builtin),
            face_key: None,
            face_error: None,
            fixed_face: false,
            cache: HashMap::new(),
        }
    }

    /// 書体を固定した OSD (デッキのメニュー表示用。内蔵のドットフォントを使う)
    pub fn with_vcr_face(std: &'static Standard) -> Self {
        Self { face: Arc::new(face::vcr(std.sample_aspect())), fixed_face: true, ..Self::new(std) }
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
        let aspect = self.std.sample_aspect();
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
        let ctx = Context::new(&p.start_datetime, field_index, self.std.field_rate);
        let mut glyphs = markup::layout(&p.markup, p.scale.clamp(1, 8), &ctx, &*self.face);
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

    /// フォント設定が変わっていれば読み直す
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
        let (face, error) = if path.is_empty() {
            (face::vcr(self.std.sample_aspect()), None)
        } else {
            match face::load(path, key.1, key.2, self.std.sample_aspect()) {
                Ok(mut f) => {
                    face::set_smoothing(&mut f, smoothing);
                    (f, None)
                }
                Err(e) => (face::vcr(self.std.sample_aspect()), Some(e)),
            }
        };
        (self.face, self.face_error) = (Arc::new(face), error);
        self.face_key = Some(key);
        self.cache.clear();
        true
    }

    fn glyph_masks(&mut self, ch: char, size: u32) -> Arc<(Mask, Mask)> {
        let face = &self.face;
        self.cache
            .entry((ch, size))
            .or_insert_with(|| {
                let m = face.mask(ch, size);
                // 縁取りは横 2 サンプル、縦 2 ライン (= 1 フィールドライン) 太らせる
                let e = m.dilate(2, 2);
                Arc::new((m, e))
            })
            .clone()
    }

    fn render(&mut self, glyphs: &[Glyph]) {
        self.overlay.clear();
        // 背景 → 影 → 縁取り → 文字 の順に重ねる
        for ([l, t, r, b], bg) in markup::bands(glyphs, self.std.sample_aspect()) {
            self.overlay.fill(l, t, r, b, bg);
        }
        let masks: Vec<_> = glyphs.iter().map(|g| self.glyph_masks(g.ch, g.style.size)).collect();
        for (g, m) in glyphs.iter().zip(&masks) {
            if let Some(c) = g.style.shadow {
                let d = 2 * g.style.size as i32;
                self.overlay.blit(&m.0, g.x + d, g.y + d, c);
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
