//! 要素を組み合わせた OSD (文字・ドット絵・メーター)。
//!
//! 要素はそれぞれ書体・色・点滅などの属性と、重ねる段 ([`OsdMode`]) を持つ。段ごとに 1 枚の
//! [`Overlay`] にまとめて描いておき、パイプラインが対応する場所で重ねる。
//! 描いた要素は中身が変わるまで使い回す。

use crate::face::{self, Face, Mask};
use crate::markup::{self, Align, Context, Glyph, Rgba, Style, band_pad, bands, layout_from, parse_color};
use crate::overlay::Overlay;
use crate::smooth::Smoothing;
use crate::params::*;
use crate::Screen;
use rarvs_core::timecode::Timecode;
use std::collections::HashMap;
use std::sync::Arc;

/// ドット絵 1 ドットの高さ [ライン / サイズ]。内蔵のドットフォントの 2 ドットぶん
const DOT_LINES: f32 = 1.5;
/// ドット絵の一辺の上限 [ドット]
const MAX_DOTS: usize = 256;
/// 縁取りの太さの上限 [画素]
const MAX_EDGE: u32 = 16;
/// 文字マスクを溜めておく数
const MASK_CACHE: usize = 2048;

const NONE: Rgba = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// 1 回の更新 (インターレースなら 1 フィールド、順次走査なら 1 フレーム) の入力
#[derive(Clone, Copy, Debug)]
pub struct SceneInput {
    /// 何回目の更新か。時計や点滅は、これと [`Screen::rate`] で進む
    pub field_index: u64,
    pub timecode: Timecode,
    /// 音声の左右のピーク (0..1)。None ならシミュレーションする
    pub audio: Option<[f32; 2]>,
}

/// 要素の枠 [画素] (左, 上, 右, 下)
pub type Rect = [i32; 4];

type MaskKey = (usize, char, u32, u32, u32, Smoothing, (u32, u32));

pub struct OsdScene {
    screen: Screen,
    layers: [Option<Layer>; 4],
    faces: HashMap<(String, u32, u32), Arc<Face>>,
    masks: HashMap<MaskKey, Arc<(Mask, Mask)>>,
    audio: Ballistics,
    simulated: Ballistics,
}

struct Layer {
    overlay: Overlay,
    items: Vec<Item>,
}

/// 描いた要素。`look` が同じなら描き直さない
struct Item {
    look: Look,
    shown: bool,
    x: i32,
    y: i32,
    sprite: Overlay,
}

#[derive(Clone, PartialEq)]
struct Look {
    element: OsdElement,
    drawing: Drawing,
}

#[derive(Clone, PartialEq)]
enum Drawing {
    Text(Vec<Glyph>),
    Dots(Grid),
}

/// 色番号の格子 (0 = 透明、n = colors[n - 1])
#[derive(Clone, PartialEq)]
struct Grid {
    w: usize,
    h: usize,
    cells: Vec<u8>,
    colors: Vec<Rgba>,
    smooth: bool,
}

fn slot(stage: OsdMode) -> usize {
    match stage {
        OsdMode::Tape => 0,
        OsdMode::Composite => 1,
        OsdMode::Capture => 2,
        OsdMode::Direct => 3,
    }
}

fn color(s: &str) -> Option<Rgba> {
    if s.trim().is_empty() { None } else { parse_color(s).flatten() }
}

/// 壊れた値 (NaN など) が来ても描画できる範囲に収める
fn within(v: f32, lo: f32, hi: f32, other: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { other }
}

impl OsdScene {
    pub fn new(screen: impl Into<Screen>) -> Self {
        Self {
            screen: screen.into(),
            layers: [const { None }; 4],
            faces: HashMap::new(),
            masks: HashMap::new(),
            audio: Ballistics::default(),
            simulated: Ballistics::default(),
        }
    }

    /// 段に重ねる画像 (何もなければ None)
    pub fn layer(&self, stage: OsdMode) -> Option<&Overlay> {
        self.layers[slot(stage)].as_ref().map(|l| &l.overlay).filter(|o| !o.is_empty())
    }

    /// すべて消す
    pub fn clear(&mut self) {
        self.layers = [const { None }; 4];
    }

    /// 表示内容を 1 フィールド進める
    pub fn update(&mut self, p: &OsdParams, input: &SceneInput) {
        if p.elements.is_empty() {
            return self.clear();
        }
        let state = self.advance(p, input);
        let mut drawn: [Vec<(Look, bool)>; 4] = Default::default();
        for e in p.elements.iter().filter(|e| e.enabled) {
            if let Some(drawing) = self.drawing(p, e, &state) {
                drawn[slot(e.stage)].push((Look { element: e.clone(), drawing }, state.shown(e)));
            }
        }
        for (i, looks) in drawn.into_iter().enumerate() {
            if looks.is_empty() {
                self.layers[i] = None;
                continue;
            }
            let mut layer =
                self.layers[i].take().unwrap_or_else(|| Layer { overlay: Overlay::new(self.screen.width, self.screen.height), items: Vec::new() });
            let mut changed = layer.items.len() != looks.len();
            let mut old = std::mem::take(&mut layer.items).into_iter();
            for (look, shown) in looks {
                let item = match old.next() {
                    Some(o) if o.look == look => {
                        changed |= o.shown != shown;
                        Item { shown, ..o }
                    }
                    _ => {
                        changed = true;
                        let (x, y, sprite) = self.render(&look);
                        Item { look, shown, x, y, sprite }
                    }
                };
                layer.items.push(item);
            }
            if changed {
                layer.overlay.clear();
                for it in layer.items.iter().filter(|i| i.shown) {
                    layer.overlay.draw(&it.sprite, it.x, it.y, within(it.look.element.opacity, 0.0, 1.0, 1.0));
                }
            }
            self.layers[i] = Some(layer);
        }
    }

    /// 要素ごとの枠 (`p.elements` と同じ順。描くものがなければ None)
    pub fn rects(&mut self, p: &OsdParams, input: &SceneInput) -> Vec<Option<Rect>> {
        let state = self.advance(p, input);
        p.elements
            .iter()
            .map(|e| {
                let drawing = self.drawing(p, e, &state)?;
                Some(self.place(e, &drawing).1)
            })
            .collect()
    }

    fn advance(&mut self, p: &OsdParams, input: &SceneInput) -> State {
        let dt = 1.0 / self.screen.rate;
        self.simulated.step(simulated_level(input.field_index as f32 * dt), dt);
        match input.audio {
            Some(a) => self.audio.step(a.map(db), dt),
            None => self.audio = self.simulated,
        }
        State::new(p, input, &self.screen, self.audio, self.simulated)
    }

    fn face(&mut self, e: &OsdElement) -> Arc<Face> {
        let path = e.font.trim();
        let key = (path.to_string(), e.font_index, e.font_dots.min(64));
        if let Some(f) = self.faces.get(&key) {
            return f.clone();
        }
        let f = Arc::new(face::open(path, key.1, key.2, &self.screen).unwrap_or_else(|_| face::vcr(self.screen.sample_aspect)));
        self.faces.insert(key, f.clone());
        f
    }

    fn drawing(&mut self, p: &OsdParams, e: &OsdElement, state: &State) -> Option<Drawing> {
        match &e.content {
            OsdContent::Text(t) => {
                let style = Style {
                    color: color(&e.color).unwrap_or(NONE),
                    edge: color(&e.edge),
                    shadow: color(&e.shadow),
                    // 要素の背景は文字ごとの帯ではなく 1 枚の四角にするので、ここでは付けない。
                    // 縦横の倍率は、並べ終わった全体に掛ける
                    gap: markup::gap(e.letter_spacing),
                    leading: markup::gap(e.line_spacing),
                    ..Style::plain(e.size.clamp(1, 8) * self.screen.scale)
                };
                let align = match e.align {
                    OsdAnchor::Start => Align::Left,
                    OsdAnchor::Center => Align::Center,
                    OsdAnchor::End => Align::Right,
                };
                let face = self.face(e);
                let mut glyphs = layout_from(&t.text, style, (0, 0), align, &state.ctx, &*face);
                if !state.ctx.blink_on() {
                    // 枠が動かないよう、消えている文字も場所は残す
                    for g in glyphs.iter_mut().filter(|g| g.style.blink) {
                        g.style = Style { color: NONE, bg: None, edge: None, shadow: None, ..g.style };
                    }
                }
                (!glyphs.is_empty()).then_some(Drawing::Text(glyphs))
            }
            OsdContent::Graphic(u) => {
                let g = p.graphics.iter().find(|g| g.id == u.graphic)?;
                graphic_grid(g, e, frame_of(u, g.frames.len(), state)).map(Drawing::Dots)
            }
            OsdContent::Meter(m) => Some(Drawing::Dots(meter_grid(m, e, state))),
        }
    }

    /// 1 ドットの大きさ [サンプル, ライン]
    fn dot(&self, e: &OsdElement) -> (f32, f32) {
        let (sx, sy) = stretch(e);
        let u = DOT_LINES * (e.size.clamp(1, 8) * self.screen.scale) as f32;
        (u * self.screen.sample_aspect * sx, u * sy)
    }

    /// 中身の原点の位置と、背景の余白を含む枠
    fn place(&self, e: &OsdElement, drawing: &Drawing) -> ((i32, i32), Rect) {
        let ((l, t, r, b), (ux, uy)) = match drawing {
            Drawing::Text(glyphs) => {
                let cells = glyphs.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), g| {
                    let right = (g.x + g.advance - g.spacing) as f32;
                    (l.min(g.x as f32), t.min(g.y as f32), r.max(right), b.max((g.y + g.height) as f32))
                });
                (cells, stretch(e))
            }
            Drawing::Dots(g) => ((0.0, 0.0, g.w as f32, g.h as f32), self.dot(e)),
        };
        let (l, t, r, b) = (l * ux, t * uy, r * ux, b * uy);
        let (w, h) = (self.screen.width, self.screen.height);
        let at = |v: f32, size: usize| within(v, -100.0, 200.0, 0.0) / 100.0 * size as f32;
        let from = |a: OsdAnchor, lo: f32, hi: f32| match a {
            OsdAnchor::Start => lo,
            OsdAnchor::Center => (lo + hi) / 2.0,
            OsdAnchor::End => hi,
        };
        let ox = (at(e.x, w) - from(e.align, l, r)).round() as i32;
        let oy = (at(e.y, h) - from(e.valign, t, b)).round() as i32;
        let pad = if color(&e.bg).is_some() { e.bg_pad.min(200) } else { 0 };
        let (px, py) = self.screen.pixels(pad);
        let (px, py) = (px as i32, py as i32);
        let rect = [
            ox + l.floor() as i32 - px,
            oy + t.floor() as i32 - py,
            ox + r.ceil() as i32 + px,
            oy + b.ceil() as i32 + py,
        ];
        ((ox, oy), rect)
    }

    /// 要素を小さな画像に描く。戻り値は画面上の位置と画像
    fn render(&mut self, look: &Look) -> (i32, i32, Overlay) {
        let e = &look.element;
        let ((ox, oy), rect) = self.place(e, &look.drawing);
        // 縁取り・影・枠からはみ出す字形のぶんを足し、画面に入る範囲だけ描く
        let edge = self.screen.pixels(e.edge_width.min(MAX_EDGE));
        let (shadow_x, shadow_y) = self.screen.pixels(e.shadow_offset.min(64));
        let (shadow_x, shadow_y) = (shadow_x as i32, shadow_y as i32);
        // 文字の帯 (`<bg>`) の余白は、枠には数えない
        let band = match &look.drawing {
            Drawing::Text(glyphs) => {
                let (sx, sy) = stretch(e);
                let pads = glyphs.iter().filter(|g| g.style.bg.is_some()).map(|g| band_pad(g.style.size, self.screen.sample_aspect));
                pads.map(|(x, y)| (x as f32 * sx).max(y as f32 * sy).ceil() as i32).max().unwrap_or(0)
            }
            Drawing::Dots(_) => 0,
        };
        let margin = (edge.0.max(edge.1) as i32 + shadow_x.max(shadow_y)).max(band) + 32 * self.screen.scale as i32;
        let (w, h) = (self.screen.width, self.screen.height);
        let (x0, y0) = ((rect[0] - margin).max(0), (rect[1] - margin).max(0));
        let (x1, y1) = ((rect[2] + margin).min(w as i32), (rect[3] + margin).min(h as i32));
        let size = |a: i32, b: i32| (b - a).max(0) as usize;
        let mut out = Overlay::new(size(x0, x1), size(y0, y1));
        if out.data.is_empty() {
            return (x0, y0, out);
        }
        let (ox, oy) = (ox - x0, oy - y0);
        if let Some(bg) = color(&e.bg) {
            out.fill(rect[0] - x0, rect[1] - y0, rect[2] - x0, rect[3] - y0, bg);
        }
        let smoothing = Smoothing::new(e.smoothing, e.smoothing_scale);
        match &look.drawing {
            Drawing::Text(glyphs) => {
                let (sx, sy) = stretch(e);
                let face = self.face(e);
                let px = |v: i32, s: f32| (v as f32 * s).round() as i32;
                for ([l, t, r, b], bg) in bands(glyphs, self.screen.sample_aspect) {
                    out.fill(ox + px(l, sx), oy + px(t, sy), ox + px(r, sx), oy + px(b, sy), bg);
                }
                let masks: Vec<_> =
                    glyphs.iter().map(|g| self.glyph(&face, g.ch, g.style.size, combined(&g.style, (sx, sy)), smoothing, edge)).collect();
                let each = || glyphs.iter().zip(&masks).map(|(g, m)| (g, m, ox + px(g.x, sx), oy + px(g.y, sy)));
                for (g, m, x, y) in each() {
                    if let Some(c) = g.style.shadow {
                        out.blit(&m.0, x + shadow_x, y + shadow_y, c);
                    }
                }
                for (g, m, x, y) in each() {
                    if let Some(c) = g.style.edge.filter(|_| edge.1 > 0) {
                        out.blit(&m.1, x, y, c);
                    }
                }
                for (g, m, x, y) in each() {
                    out.blit(&m.0, x, y, g.style.color);
                }
            }
            Drawing::Dots(g) => {
                let smoothing = if g.smooth { smoothing } else { Smoothing::NONE };
                let labels: Vec<u8> = (1..=g.colors.len() as u8).filter(|l| g.cells.contains(l)).collect();
                let dist = |a: u8, b: u8| color_distance(g.color(a), g.color(b));
                let covers = smoothing.cover(&g.cells, g.w, g.h, &labels, &dist);
                let n = smoothing.factor();
                let (ux, uy) = self.dot(e);
                let masks: Vec<Mask> = covers
                    .iter()
                    .map(|c| face::resample(c, n * g.w, n * g.h, ux / n as f32, uy / n as f32, 0.0, 0.0))
                    .collect();
                let Some(first) = masks.first() else { return (x0, y0, out) };
                // 透明でない部分全体の形 (色の境目では被覆率を足し合わせる)
                let mut whole = Mask { data: vec![0.0; first.data.len()], ..first.clone() };
                let mut picture = Overlay::new(whole.w, whole.h);
                for (m, &l) in masks.iter().zip(&labels) {
                    let c = g.color(l);
                    for ((o, w), &a) in picture.data.iter_mut().zip(&mut whole.data).zip(&m.data) {
                        let a = a * c.a;
                        *w = (*w + a).min(1.0);
                        for (o, v) in o.iter_mut().zip([c.r * a, c.g * a, c.b * a, a]) {
                            *o += v;
                        }
                    }
                }
                picture.mark_all();
                if let Some(c) = color(&e.shadow) {
                    out.blit(&whole, ox + shadow_x, oy + shadow_y, c);
                }
                if let Some(c) = color(&e.edge).filter(|_| edge.1 > 0) {
                    out.blit(&whole.dilate(edge.0 as usize, edge.1 as usize), ox, oy, c);
                }
                out.draw(&picture, ox + whole.x, oy + whole.y, 1.0);
            }
        }
        (x0, y0, out)
    }

    fn glyph(
        &mut self,
        face: &Arc<Face>,
        ch: char,
        size: u32,
        scale: (f32, f32),
        smoothing: Smoothing,
        edge: (u32, u32),
    ) -> Arc<(Mask, Mask)> {
        if self.masks.len() > MASK_CACHE {
            self.masks.clear();
        }
        // 書体は faces が持ち続けるので、アドレスで区別できる
        let key = (Arc::as_ptr(face) as usize, ch, size, scale.0.to_bits(), scale.1.to_bits(), smoothing, edge);
        self.masks
            .entry(key)
            .or_insert_with(|| {
                let m = face.mask_with(ch, size, scale, smoothing);
                let e = if edge.1 > 0 { m.dilate(edge.0 as usize, edge.1 as usize) } else { Mask::default() };
                Arc::new((m, e))
            })
            .clone()
    }
}

impl Grid {
    fn color(&self, label: u8) -> Rgba {
        if label == 0 { NONE } else { self.colors.get(label as usize - 1).copied().unwrap_or(NONE) }
    }
}

fn stretch(e: &OsdElement) -> (f32, f32) {
    markup::stretch(e.width, e.height)
}

/// 要素の倍率に、タグで付けた倍率を掛ける
fn combined(s: &Style, (sx, sy): (f32, f32)) -> (f32, f32) {
    markup::stretch(s.stretch.0 * sx, s.stretch.1 * sy)
}

/// 角の補間に使う 2 色の差 (0..1)。違う色なら 0 にはしない
fn color_distance(a: Rgba, b: Rgba) -> f32 {
    if a == b {
        return 0.0;
    }
    if (a.a > 0.0) != (b.a > 0.0) {
        return 1.0;
    }
    let d = [a.r - b.r, a.g - b.g, a.b - b.b, a.a - b.a].iter().map(|v| v * v).sum::<f32>();
    (d / 3.0).sqrt().clamp(0.05, 1.0)
}

fn frame_of(u: &OsdGraphicUse, count: usize, state: &State) -> usize {
    let last = count.saturating_sub(1);
    let by_level = |v: f32| (v * last as f32 - 1e-4).ceil().max(0.0) as usize;
    match u.drive {
        OsdDrive::Fixed => (u.frame as usize).min(last),
        OsdDrive::Animate => (state.ctx.elapsed() * within(u.fps, 0.0, 60.0, 0.0) as f64) as usize % count.max(1),
        OsdDrive::Battery => by_level(state.battery).min(last),
        OsdDrive::Tape => by_level(state.tape).min(last),
    }
}

fn graphic_grid(g: &OsdGraphic, e: &OsdElement, frame: usize) -> Option<Grid> {
    let (w, h) = ((g.width as usize).min(MAX_DOTS), (g.height as usize).min(MAX_DOTS));
    let rows = g.frames.get(frame)?;
    if w == 0 || h == 0 {
        return None;
    }
    let colors: Vec<Rgba> = g
        .palette
        .iter()
        .take(36)
        .map(|c| {
            match c.as_str() {
                "fg" => color(&e.color),
                "edge" => color(&e.edge),
                c => color(c),
            }
            .unwrap_or(NONE)
        })
        .collect();
    let mut cells = vec![0u8; w * h];
    for (row, line) in cells.chunks_exact_mut(w).zip(rows) {
        for (o, ch) in row.iter_mut().zip(line.chars()) {
            *o = ch.to_digit(36).filter(|&i| (i as usize) < colors.len()).map_or(0, |i| i as u8 + 1);
        }
    }
    Some(Grid { w, h, cells, colors, smooth: true })
}

fn meter_grid(m: &OsdMeter, e: &OsdElement, state: &State) -> Grid {
    const ON: u8 = 1;
    const HIGH: u8 = 2;
    const OFF: u8 = 3;
    let (len, thick) = (m.length.clamp(1, MAX_DOTS as u32) as usize, m.thickness.clamp(1, 64) as usize);
    let min_db = within(m.min_db, -96.0, -1.0, -40.0);
    let scale = |db: f32| (1.0 - db / min_db).clamp(0.0, 1.0);
    let sound = |b: &Ballistics| {
        let (level, peak) = (b.level.map(scale), b.peak.map(scale));
        let bar = |level: f32, peak: f32| (level, m.peak_hold.then_some(peak));
        if m.mono {
            vec![bar(level[0].max(level[1]), peak[0].max(peak[1]))]
        } else {
            vec![bar(level[0], peak[0]), bar(level[1], peak[1])]
        }
    };
    let bars = match m.source {
        OsdMeterSource::Audio => sound(&state.audio),
        OsdMeterSource::Simulated => sound(&state.simulated),
        OsdMeterSource::Battery => vec![(state.battery, None)],
        OsdMeterSource::Tape => vec![(state.tape, None)],
    };
    // 区切りは間に 1 ドット空ける。ドット数が足りなければ区切りを減らす
    let segments = (m.segments as usize).min(len.div_ceil(2));
    let gap = m.gap.min(64) as usize;
    let across = bars.len() * thick + (bars.len() - 1) * gap;
    let (w, h) = if m.vertical { (across, len) } else { (len, across) };
    let mut cells = vec![0u8; w * h];
    let high = within(m.high_from, 0.0, 1.0, 1.0);
    // 目盛 1 つ: (始め, 終わり, 点く値)
    let marks: Vec<(usize, usize, f32)> = if segments == 0 {
        (0..len).map(|i| (i, i + 1, (i as f32 + 0.5) / len as f32)).collect()
    } else {
        let start = |k: usize| (k * (len + 1)) / segments;
        (0..segments).map(|k| (start(k), start(k + 1) - 1, (k as f32 + 0.5) / segments as f32)).collect()
    };
    for (b, &(value, peak)) in bars.iter().enumerate() {
        let peak_mark = peak.and_then(|p| marks.iter().rposition(|m| m.2 <= p));
        for (k, &(from, to, at)) in marks.iter().enumerate() {
            let label = match (at <= value || peak_mark == Some(k), at >= high) {
                (true, true) => HIGH,
                (true, false) => ON,
                _ => OFF,
            };
            for along in from..to {
                for t in 0..thick {
                    let side = b * (thick + gap) + t;
                    let i = if m.vertical { (len - 1 - along) * w + side } else { side * w + along };
                    cells[i] = label;
                }
            }
        }
    }
    let colors = [&e.color, &m.color_high, &m.color_off].map(|c| color(c).unwrap_or(NONE)).to_vec();
    Grid { w, h, cells, colors, smooth: false }
}

/// このフィールドの状態
struct State {
    ctx: Context,
    /// テープ・バッテリーの残り (0..1)
    tape: f32,
    battery: f32,
    tape_low: bool,
    battery_low: bool,
    audio: Ballistics,
    simulated: Ballistics,
}

impl State {
    fn new(p: &OsdParams, input: &SceneInput, screen: &Screen, audio: Ballistics, simulated: Ballistics) -> Self {
        let ctx = Context::on(screen, &p.start_datetime, input.field_index);
        let s = &p.sim;
        let minutes = (ctx.elapsed() / 60.0) as f32 * within(s.rate, 0.0, 10_000.0, 1.0);
        let total = within(s.tape_minutes, 0.1, 10_000.0, 120.0);
        let left = (total - within(s.tape_used, 0.0, total, 0.0) - minutes).max(0.0);
        let battery = (within(s.battery_start, 0.0, 100.0, 100.0) / 100.0
            - minutes / within(s.battery_minutes, 0.1, 100_000.0, 90.0))
        .max(0.0);
        // 残り時間は分の端数を切り上げる (120 分テープは 2:00 から始まる)
        let min = left.ceil() as u32;
        let ctx = ctx.with_vars(vec![
            ("remain", format!("{}:{:02}", min / 60, min % 60)),
            ("remain_min", min.to_string()),
            ("battery", format!("{:.0}", (battery * 100.0).ceil())),
        ]);
        let ctx = ctx.with_timecode(input.timecode, screen.timecode, screen.field(input.field_index));
        Self {
            ctx,
            tape: left / total,
            battery,
            tape_low: left <= s.tape_low,
            battery_low: battery * 100.0 <= s.battery_low,
            audio,
            simulated,
        }
    }

    fn shown(&self, e: &OsdElement) -> bool {
        let hz = within(e.blink_hz, 0.0, 30.0, 0.0) as f64;
        let active = match e.blink_when {
            OsdBlinkWhen::Always => true,
            OsdBlinkWhen::BatteryLow => self.battery_low,
            OsdBlinkWhen::TapeLow => self.tape_low,
        };
        hz <= 0.0 || !active || (self.ctx.elapsed() * hz).fract() < within(e.blink_duty, 0.0, 1.0, 0.5) as f64
    }
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-5).log10()
}

/// メーターの針の動き: 上がるのはすぐ、下がるのはゆっくり。ピークはしばらく止まってから落ちる [dBFS]
#[derive(Clone, Copy)]
struct Ballistics {
    level: [f32; 2],
    peak: [f32; 2],
    held: [f32; 2],
}

impl Default for Ballistics {
    fn default() -> Self {
        Self { level: [-100.0; 2], peak: [-100.0; 2], held: [0.0; 2] }
    }
}

impl Ballistics {
    fn step(&mut self, input: [f32; 2], dt: f32) {
        const FALL_DB_PER_S: f32 = 26.0;
        const HOLD_S: f32 = 1.2;
        for c in 0..2 {
            self.level[c] = input[c].max(self.level[c] - FALL_DB_PER_S * dt).max(-100.0);
            self.held[c] += dt;
            if self.level[c] >= self.peak[c] {
                (self.peak[c], self.held[c]) = (self.level[c], 0.0);
            } else if self.held[c] > HOLD_S {
                self.peak[c] = (self.peak[c] - FALL_DB_PER_S * dt).max(self.level[c]);
            }
        }
    }
}

/// 話し声のように動くレベル [dBFS]。時刻だけで決まる
fn simulated_level(t: f32) -> [f32; 2] {
    let hash = |i: i32, k: u32| {
        let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77);
        x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
        x = (x ^ (x >> 12)).wrapping_mul(0x297A_2D39);
        (x ^ (x >> 15)) as f32 / u32::MAX as f32
    };
    let noise = |f: f32, k: u32| {
        let (i, u) = ((t * f).floor(), (t * f).fract());
        let u = u * u * (3.0 - 2.0 * u);
        hash(i as i32, k) * (1.0 - u) + hash(i as i32 + 1, k) * u
    };
    let voice = -34.0 + 22.0 * noise(0.7, 1) + 14.0 * noise(6.0, 2);
    [voice + 6.0 * (noise(3.0, 3) - 0.5), voice + 6.0 * (noise(3.0, 4) - 0.5)].map(|v| v.min(0.0))
}

#[cfg(test)]
#[path = "scene_tests.rs"]
mod tests;
