//! OSD マークアップの解析とレイアウト。
//!
//! ```text
//! <pos=48,40><edge=black>PLAY ▶</edge>
//! <pos=706,400><align=right><color=#ffd84a><bg=#0000c0>{MON}.{D} {Y}</bg></color>
//! ```
//!
//! # タグ
//! 囲みタグ (`</名前>` で閉じる。入れ子可):
//! - `<color=色>` 文字色
//! - `<bg=色>` 文字の背景 (帯)
//! - `<edge=色>` 縁取り
//! - `<shadow=色>` 右下の影
//! - `<size=N>` ドットの大きさ (1〜8)
//! - `<width=N>` `<height=N>` 文字の横・縦の倍率 (0.1〜8)。`<height=2>` で縦倍角、`<width=2><height=2>` で 4 倍角。
//!   全体の倍率の設定があれば、それに掛かる
//! - `<spacing=N>` 字間に足すドット数 (負なら詰める)。1 ドットは、内蔵のドットフォントの 1 ドット (全角の幅の 1/16) で、横の倍率に従う
//! - `<leading=N>` 行間に足すドット数。縦の倍率に従う
//! - `<blink>` 約 1 Hz で点滅
//!
//! 単独タグ:
//! - `<pos=X,Y>` 以降の行の基準位置 (NTSC は 754×480、PAL は 922×576 の画素座標。ほかの画面では 754×480 とみなす)
//! - `<align=left|center|right>` 基準位置に対する行の揃え
//!
//! 色は `#rgb` `#rrggbb` `#rrggbbaa` か色名 (white, black, red, green, blue, yellow, cyan,
//! magenta, gray, orange, none)。
//!
//! # 置換
//! `{counter}` (H:MM:SS テープカウンタ), `{date}` (NOV.23 2026), `{time}` (14:30:00),
//! `{Y}` `{M}` `{D}` `{h}` `{m}` `{s}` `{MON}` `{h12}` `{ampm}` `{f}` (フレーム。30 fps なら 00〜29)。
//! 時刻は `start_datetime` から経過フィールド数だけ進む。
//! 要素の表示 ([`crate::scene`]) では `{remain}` (テープ残量 H:MM), `{remain_min}` (分), `{battery}` (%),
//! `{tc}` `{tcr}` `{hh}` `{mm}` `{ss}` `{ff}` `{sep}` `{frame}` `{field}` (タイムコード。`{hh:1}` のように桁数を付けられる。
//! [`rarvs_core::timecode::Timecode::expand`]) も使える。
//!
//! `{var:名前}` は、スクリプトが `set` で決めた値 ([`crate::script`])。まだ決めていなければ何も出ない。
//!
//! `{icon:名前}` は、内蔵のドットフォントのアイコン (`fonts/rarvs_osd.txt`)。ほかの書体では出ない。
//!
//! `\<` `\{` `\\` で記号そのものを書ける。解釈できないタグや置換はそのまま表示する。

use crate::Screen;
use rarvs_core::timecode::{Timecode, TimecodeRate};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub(crate) const WHITE: Rgba = Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };

    fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
    }
}

/// 色を解釈する。`Some(None)` は "none" (描かない)。
pub fn parse_color(s: &str) -> Option<Option<Rgba>> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        let nib = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
        let b = hex.as_bytes();
        let byte = |i: usize| Some(nib(b[i])? * 16 + nib(b[i + 1])?);
        return match b.len() {
            3 => {
                let (r, g, bl) = (nib(b[0])?, nib(b[1])?, nib(b[2])?);
                Some(Some(Rgba::rgb8(r * 17, g * 17, bl * 17)))
            }
            6 => Some(Some(Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?))),
            8 => {
                let mut c = Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?);
                c.a = byte(6)? as f32 / 255.0;
                Some(Some(c))
            }
            _ => None,
        };
    }
    let (r, g, b) = match s.as_str() {
        "none" | "transparent" | "off" => return Some(None),
        "white" => (255, 255, 255),
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "green" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" => (0, 255, 255),
        "magenta" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "orange" => (255, 160, 0),
        _ => return None,
    };
    Some(Some(Rgba::rgb8(r, g, b)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub color: Rgba,
    pub bg: Option<Rgba>,
    pub edge: Option<Rgba>,
    pub shadow: Option<Rgba>,
    pub blink: bool,
    pub size: u32,
    /// 文字の横・縦の倍率
    pub stretch: (f32, f32),
    /// 字間・行間に足す量 [ドット]
    pub gap: f32,
    pub leading: f32,
}

impl Style {
    /// 色だけが付いた、大きさ `size` の文字
    pub fn plain(size: u32) -> Self {
        Self {
            color: Rgba::WHITE,
            bg: None,
            edge: None,
            shadow: None,
            blink: false,
            size,
            stretch: (1.0, 1.0),
            gap: 0.0,
            leading: 0.0,
        }
    }
}

/// 横・縦の倍率を、描ける範囲に収める
pub(crate) fn stretch(width: f32, height: f32) -> (f32, f32) {
    let within = |v: f32| if v.is_finite() { v.clamp(0.1, 8.0) } else { 1.0 };
    (within(width), within(height))
}

/// 字間・行間に足すドット数を、扱える範囲に収める
pub(crate) fn gap(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-64.0, 256.0) } else { 0.0 }
}

/// 配置済みの 1 文字 (x, y はセル左上の画素座標)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub x: i32,
    pub y: i32,
    pub ch: char,
    pub style: Style,
    /// 送り幅 (字間込み) [サンプル]
    pub advance: i32,
    /// 送り幅のうち字間の分 [サンプル]
    pub spacing: i32,
    /// セルの高さ [ライン]
    pub height: i32,
}

/// 文字の背景の帯の余白 [サンプル, ライン]。`aspect` は正方形 1 つのサンプル幅
pub(crate) fn band_pad(size: u32, aspect: f32) -> (i32, i32) {
    let pad = 2 * size as i32;
    ((pad as f32 * aspect).round() as i32, pad)
}

/// 文字の背景の帯 ([左, 上, 右, 下], 色)。1 文字に 1 枚で、続く帯どうしは重ならずに接する。
/// 字形がセルの端まであっても縁取りやにじみがはみ出さないよう、帯の両端と上下に余白を足す
pub(crate) fn bands(glyphs: &[Glyph], aspect: f32) -> Vec<([i32; 4], Rgba)> {
    let left = |g: &Glyph| g.x - g.spacing / 2;
    let joined = |a: &Glyph, b: &Glyph| {
        a.style.bg.is_some() && b.style.bg.is_some() && a.x + a.advance == b.x && a.y < b.y + b.height && b.y < a.y + a.height
    };
    let band = |(i, g): (usize, &Glyph)| {
        let bg = g.style.bg?;
        let (px, py) = band_pad(g.style.size, aspect);
        let l = if i > 0 && joined(&glyphs[i - 1], g) { left(g) } else { left(g) - px };
        let r = match glyphs.get(i + 1).filter(|n| joined(g, n)) {
            Some(n) => left(n),
            None => left(g) + g.advance + px,
        };
        Some(([l, g.y - py, r, g.y + g.height + py], bg))
    };
    glyphs.iter().enumerate().filter_map(band).collect()
}

/// 書体の寸法。単位は横がサンプル、縦がライン。
pub trait Metrics {
    /// 文字送り (字間込み)
    fn advance(&self, ch: char, size: u32) -> i32;
    /// 文字送りに含まれる字間 (行末では幅に数えない)
    fn spacing(&self, ch: char, size: u32) -> i32;
    /// セル上端からベースラインまで
    fn baseline(&self, size: u32) -> i32;
    /// 字間・行間を数える 1 ドットの大きさ [サンプル, ライン]
    fn dot(&self, size: u32) -> (f32, f32);
    /// セルの高さ
    fn cell_height(&self, size: u32) -> i32;
    /// 行送り
    fn line_height(&self, size: u32) -> i32 {
        self.cell_height(size) + 6 * size as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
}

/// 置換に使う時刻情報
pub struct Context {
    /// 経過時間 [s]
    elapsed: f64,
    /// 現在時刻 (Unix 秒相当, タイムゾーンなし)
    now: i64,
    /// 要素の表示でだけ使える置換 (名前, 値)
    vars: Vec<(&'static str, String)>,
    /// スクリプトの決めた値
    user: Option<Arc<BTreeMap<String, String>>>,
    /// 要素の表示でだけ使えるタイムコード (値, テレビ方式, フィールド)
    timecode: Option<(Timecode, TimecodeRate, u8)>,
    /// 1 秒のフレーム数 (呼び値)
    fps: u32,
    /// 大きさの倍率 ([`Screen::scale`]) と、`<pos>` の座標に掛ける倍率
    scale: u32,
    pos: (f32, f32),
}

impl Context {
    /// NTSC / PAL の画面の置換。`field_rate`: フィールド周波数 [Hz]
    pub fn new(start_datetime: &str, field_index: u64, field_rate: f32) -> Self {
        let elapsed = field_index as f64 / field_rate as f64;
        let start = parse_datetime(start_datetime).unwrap_or(946_684_800); // 2000-01-01
        Self { elapsed, now: start + elapsed as i64, vars: Vec::new(), user: None, timecode: None, fps: (field_rate / 2.0).round() as u32, scale: 1, pos: (1.0, 1.0) }
    }

    /// 画面 `s` で `index` 回目の更新のときの置換と座標
    pub fn on(s: &Screen, start_datetime: &str, index: u64) -> Self {
        let pos = (s.width as f32 / s.markup_size.0 as f32, s.height as f32 / s.markup_size.1 as f32);
        Self { fps: s.timecode.fps() as u32, scale: s.scale, pos, ..Self::new(start_datetime, index, s.rate) }
    }

    /// `<pos>` の座標を、画面の画素の位置にする
    pub(crate) fn place(&self, (x, y): (i32, i32)) -> (i32, i32) {
        ((x as f32 * self.pos.0).round() as i32, (y as f32 * self.pos.1).round() as i32)
    }

    pub(crate) fn with_vars(self, vars: Vec<(&'static str, String)>) -> Self {
        Self { vars, ..self }
    }

    pub(crate) fn with_user(self, user: Arc<BTreeMap<String, String>>) -> Self {
        Self { user: Some(user), ..self }
    }

    /// 現在時刻を差し替える
    pub(crate) fn with_now(self, now: i64) -> Self {
        Self { now, ..self }
    }

    pub(crate) fn with_timecode(self, tc: Timecode, rate: TimecodeRate, parity: u8) -> Self {
        Self { timecode: Some((tc, rate, parity)), ..self }
    }

    pub(crate) fn elapsed(&self) -> f64 {
        self.elapsed
    }

    pub fn blink_on(&self) -> bool {
        (self.elapsed * 2.0) as u64 % 2 == 0
    }

    fn expand(&self, key: &str) -> Option<String> {
        const MON: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
        let days = self.now.div_euclid(86_400);
        let sod = self.now.rem_euclid(86_400);
        let (y, mo, d) = civil_from_days(days);
        let (h, mi, s) = (sod / 3600, sod / 60 % 60, sod % 60);
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let el = self.elapsed as u64;
        if let Some((_, v)) = self.vars.iter().find(|(k, _)| *k == key) {
            return Some(v.clone());
        }
        if let Some(v) = self.timecode.and_then(|(tc, rate, parity)| tc.expand(rate, parity, key)) {
            return Some(v);
        }
        if let (Some(user), Some(name)) = (&self.user, key.strip_prefix("var:")) {
            return Some(user.get(name.trim()).cloned().unwrap_or_default());
        }
        if let Some(name) = key.strip_prefix("icon:") {
            return crate::dots::icon(name.trim()).map(String::from);
        }
        Some(match key {
            "counter" => format!("{}:{:02}:{:02}", el / 3600, el / 60 % 60, el % 60),
            "date" => format!("{}.{} {}", MON[mo as usize - 1], d, y),
            "time" => format!("{h:02}:{mi:02}:{s:02}"),
            "Y" => y.to_string(),
            "M" => format!("{mo:02}"),
            "D" => format!("{d:02}"),
            "h" => format!("{h:02}"),
            "m" => format!("{mi:02}"),
            "s" => format!("{s:02}"),
            "MON" => MON[mo as usize - 1].to_string(),
            "h12" => h12.to_string(),
            "ampm" => (if h < 12 { "AM" } else { "PM" }).to_string(),
            "f" => format!("{:02}", (self.elapsed.fract() * self.fps as f64) as u32),
            _ => return None,
        })
    }
}

/// "YYYY-MM-DD HH:MM[:SS]" (区切りは - / . と空白・T を許容) を Unix 秒相当に変換する
pub fn parse_datetime(s: &str) -> Option<i64> {
    let nums: Vec<i64> = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|t| !t.is_empty())
        .map(|t| t.parse().ok())
        .collect::<Option<_>>()?;
    if nums.len() < 3 {
        return None;
    }
    let (y, mo, d) = (nums[0], nums[1], nums[2]);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let h = nums.get(3).copied().unwrap_or(0).clamp(0, 23);
    let mi = nums.get(4).copied().unwrap_or(0).clamp(0, 59);
    let sec = nums.get(5).copied().unwrap_or(0).clamp(0, 59);
    Some(days_from_civil(y, mo as u32, d as u32) * 86_400 + h * 3600 + mi * 60 + sec)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + (m <= 2) as i64;
    (y, m, d)
}

/// レイアウト中の 1 行
struct Line {
    x: i32,
    y: i32,
    align: Align,
    chars: Vec<(char, Style)>,
}

struct Layout<'a> {
    out: Vec<Glyph>,
    line: Line,
    m: &'a dyn Metrics,
}

fn scaled(v: i32, by: f32) -> i32 {
    (v as f32 * by).round() as i32
}

impl Layout<'_> {
    /// 現在の行を確定して配置する
    fn flush(&mut self) {
        let (line, m) = (&mut self.line, self.m);
        // 送りと、そのうちの字間
        let step = |c: char, s: &Style| {
            let gap = (s.gap * m.dot(s.size).0 * s.stretch.0).round() as i32;
            (scaled(m.advance(c, s.size), s.stretch.0) + gap, scaled(m.spacing(c, s.size), s.stretch.0) + gap)
        };
        let base = |s: &Style| scaled(m.baseline(s.size), s.stretch.1);
        let width: i32 =
            line.chars.iter().map(|(c, s)| step(*c, s).0).sum::<i32>() - line.chars.last().map_or(0, |(c, s)| step(*c, s).1);
        let mut x = match line.align {
            Align::Left => line.x,
            Align::Center => line.x - width / 2,
            Align::Right => line.x - width,
        };
        // 大きさの違う文字はベースラインを揃える
        let max_base = line.chars.iter().map(|(_, s)| base(s)).max().unwrap_or(0);
        for (ch, style) in line.chars.drain(..) {
            let (advance, spacing) = step(ch, &style);
            self.out.push(Glyph {
                x,
                y: line.y + max_base - base(&style),
                ch,
                style,
                advance,
                spacing,
                height: scaled(m.cell_height(style.size), style.stretch.1),
            });
            x += advance;
        }
    }

    /// 行送りは、行の中でいちばん大きいもの (空の行では `cur`) に合わせる
    fn newline(&mut self, cur: Style) {
        let height = |s: &Style| {
            scaled(self.m.line_height(s.size), s.stretch.1) + (s.leading * self.m.dot(s.size).1 * s.stretch.1).round() as i32
        };
        let height = self.line.chars.iter().map(|(_, s)| height(s)).max().unwrap_or_else(|| height(&cur));
        self.flush();
        self.line.y += height;
    }
}

/// マークアップを解釈して配置済みの文字列を返す
pub fn layout(src: &str, default_size: u32, ctx: &Context, metrics: &dyn Metrics) -> Vec<Glyph> {
    layout_from(src, Style::plain(default_size * ctx.scale), ctx.place(ORIGIN), Align::Left, ctx, metrics)
}

/// `<pos>` のないときの基準位置
pub(crate) const ORIGIN: (i32, i32) = (48, 40);

/// 既定の書式・基準位置・揃えを指定する [`layout`]
pub(crate) fn layout_from(
    src: &str,
    base: Style,
    (x, y): (i32, i32),
    align: Align,
    ctx: &Context,
    metrics: &dyn Metrics,
) -> Vec<Glyph> {
    let mut colors = vec![base.color];
    let mut bgs = vec![base.bg];
    let mut edges = vec![base.edge];
    let mut shadows = vec![base.shadow];
    let mut sizes = vec![base.size];
    let mut widths = vec![1.0];
    let mut heights = vec![1.0];
    let mut gaps = vec![base.gap];
    let mut leadings = vec![base.leading];
    let mut blink = 0u32;
    let mut lay =
        Layout { out: Vec::new(), line: Line { x, y, align, chars: Vec::new() }, m: metrics };

    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let style = Style {
            color: *colors.last().unwrap(),
            bg: *bgs.last().unwrap(),
            edge: *edges.last().unwrap(),
            shadow: *shadows.last().unwrap(),
            blink: blink > 0,
            size: *sizes.last().unwrap(),
            stretch: stretch(base.stretch.0 * widths.last().unwrap(), base.stretch.1 * heights.last().unwrap()),
            gap: *gaps.last().unwrap(),
            leading: *leadings.last().unwrap(),
        };
        let c = chars[i];
        match c {
            '\r' => {}
            '\n' => lay.newline(style),
            '\\' if i + 1 < chars.len() && matches!(chars[i + 1], '<' | '{' | '\\') => {
                lay.line.chars.push((chars[i + 1], style));
                i += 1;
            }
            '<' | '{' => {
                let close = if c == '<' { '>' } else { '}' };
                let end = chars[i + 1..].iter().position(|&x| x == close || x == '\n').map(|p| i + 1 + p);
                let inner: Option<String> =
                    end.filter(|&e| chars[e] == close).map(|e| chars[i + 1..e].iter().collect());
                let handled = match (&inner, c) {
                    (Some(tag), '<') => {
                        let tag = tag.trim();
                        if let Some(name) = tag.strip_prefix('/') {
                            fn pop<T>(v: &mut Vec<T>) {
                                if v.len() > 1 {
                                    v.pop();
                                }
                            }
                            match name.trim().to_ascii_lowercase().as_str() {
                                "color" => pop(&mut colors),
                                "bg" => pop(&mut bgs),
                                "edge" => pop(&mut edges),
                                "shadow" => pop(&mut shadows),
                                "size" => pop(&mut sizes),
                                "width" => pop(&mut widths),
                                "height" => pop(&mut heights),
                                "spacing" => pop(&mut gaps),
                                "leading" => pop(&mut leadings),
                                "blink" => blink = blink.saturating_sub(1),
                                _ => {}
                            }
                            matches!(
                                name.trim().to_ascii_lowercase().as_str(),
                                "color" | "bg" | "edge" | "shadow" | "size" | "width" | "height" | "spacing" | "leading" | "blink"
                            )
                        } else {
                            let (name, val) = match tag.split_once('=') {
                                Some((n, v)) => (n.trim().to_ascii_lowercase(), Some(v.trim())),
                                None => (tag.to_ascii_lowercase(), None),
                            };
                            match (name.as_str(), val) {
                                ("color", Some(v)) => match parse_color(v) {
                                    Some(col) => {
                                        colors.push(col.unwrap_or(Rgba { a: 0.0, ..Rgba::WHITE }));
                                        true
                                    }
                                    None => false,
                                },
                                ("bg", Some(v)) => parse_color(v).map(|c| bgs.push(c)).is_some(),
                                ("edge", Some(v)) => parse_color(v).map(|c| edges.push(c)).is_some(),
                                ("shadow", Some(v)) => parse_color(v).map(|c| shadows.push(c)).is_some(),
                                ("size", Some(v)) => match v.parse::<u32>() {
                                    Ok(n) => {
                                        sizes.push(n.clamp(1, 8) * ctx.scale);
                                        true
                                    }
                                    Err(_) => false,
                                },
                                ("width" | "height" | "spacing" | "leading", Some(v)) => {
                                    let v = v.parse::<f32>().ok().filter(|v| v.is_finite());
                                    v.map(|v| match name.as_str() {
                                        "width" => widths.push(stretch(v, 1.0).0),
                                        "height" => heights.push(stretch(1.0, v).1),
                                        "spacing" => gaps.push(gap(v)),
                                        _ => leadings.push(gap(v)),
                                    })
                                    .is_some()
                                }
                                ("blink", None) => {
                                    blink += 1;
                                    true
                                }
                                ("pos", Some(v)) => {
                                    let xy: Vec<i32> = v
                                        .split(',')
                                        .filter_map(|t| t.trim().parse::<f32>().ok().map(|f| f.round() as i32))
                                        .collect();
                                    if xy.len() == 2 {
                                        if !lay.line.chars.is_empty() {
                                            lay.flush();
                                        }
                                        (lay.line.x, lay.line.y) = ctx.place((xy[0], xy[1]));
                                        true
                                    } else {
                                        false
                                    }
                                }
                                ("align", Some(v)) => {
                                    let a = match v.to_ascii_lowercase().as_str() {
                                        "left" => Some(Align::Left),
                                        "center" | "centre" => Some(Align::Center),
                                        "right" => Some(Align::Right),
                                        _ => None,
                                    };
                                    a.map(|a| lay.line.align = a).is_some()
                                }
                                _ => false,
                            }
                        }
                    }
                    (Some(key), '{') => match ctx.expand(key.trim()) {
                        Some(text) => {
                            for ch in text.chars() {
                                match ch {
                                    '\r' => {}
                                    '\n' => lay.newline(style),
                                    _ => lay.line.chars.push((ch, style)),
                                }
                            }
                            true
                        }
                        None => false,
                    },
                    _ => false,
                };
                if handled {
                    i = end.unwrap();
                } else {
                    lay.line.chars.push((c, style));
                }
            }
            _ => lay.line.chars.push((c, style)),
        }
        i += 1;
    }
    lay.flush();
    lay.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::Face;

    /// 画素が正方形の画面
    fn square() -> Screen {
        Screen::progressive(640, 480, (4, 3), 30.0)
    }

    /// 大きな画面でも、同じマークアップが画面の同じ割合の所に出る。フレームの置換は画面の速さで数える
    #[test]
    fn other_screens() {
        let hd = Screen::progressive(1508, 960, (4, 3), 24.0);
        let at = |s: &Screen, index| {
            let ctx = Context::on(s, "2000-01-01", index);
            layout("<pos=100,50>A<size=3>{f}", 2, &ctx, &crate::face::vcr(s.sample_aspect))
        };
        let (sd, hd) = (at(&(&rarvs_core::timing::NTSC).into(), 0), at(&hd, 23));
        // 縦の位置は、字の置き場所の丸めで 1 画素ずれることがある
        assert_eq!((hd[0].x, hd[0].height), (2 * sd[0].x, 2 * sd[0].height));
        assert!((hd[0].y - 2 * sd[0].y).abs() <= 1);
        assert_eq!(hd[1].style.size, 6);
        assert_eq!(hd[1..].iter().map(|g| g.ch).collect::<String>(), "23");
    }

    #[test]
    fn date_roundtrip() {
        let t = parse_datetime("1995-08-12 14:30:05").unwrap();
        let ctx = Context { elapsed: 0.0, now: t, ..Context::new("", 0, 60.0) };
        assert_eq!(ctx.expand("date").unwrap(), "AUG.12 1995");
        assert_eq!(ctx.expand("time").unwrap(), "14:30:05");
        let ctx = Context { elapsed: 3725.5, now: parse_datetime("2000-02-29 23:59:59").unwrap() + 1, ..Context::new("", 0, 60.0) };
        assert_eq!(ctx.expand("counter").unwrap(), "1:02:05");
        assert_eq!(ctx.expand("date").unwrap(), "MAR.1 2000");
        assert_eq!(ctx.expand("ampm").unwrap(), "AM");
        assert_eq!(ctx.expand("h12").unwrap(), "12");
    }

    /// 要素の文字ではタイムコードの置換が使え、時計の置換と混ざらない
    #[test]
    fn timecode_tokens() {
        let ntsc = &rarvs_core::timing::NTSC;
        let ctx = Context::new("2000-01-01 12:34:56", 0, ntsc.field_rate);
        assert_eq!(ctx.expand("hh"), None);
        let ctx = ctx.with_timecode(Timecode::from_frame(ntsc, 1800), ntsc.into(), 1);
        let get = |k| ctx.expand(k).unwrap();
        assert_eq!([get("tc"), get("mm:1"), get("sep"), get("frame:6"), get("field")], ["00:01:00;02", "1", ";", "001800", "2"]);
        assert_eq!([get("h"), get("m"), get("s")], ["12", "34", "56"]);
    }

    #[test]
    fn tags_and_layout() {
        let ctx = Context::new("2000-01-01", 0, rarvs_core::timing::NTSC.field_rate);
        let g = layout("<pos=100,50><color=red>AB</color>C\n<size=3>D</size>\\<x<bogus>", 2, &ctx, &Face::default());
        let s: String = g.iter().map(|g| g.ch).collect();
        assert_eq!(s, "ABCD<x<bogus>");
        assert_eq!((g[0].x, g[0].y), (100, 50));
        assert_eq!(g[1].x, 100 + 24);
        assert_eq!(g[0].style.color, Rgba::rgb8(255, 0, 0));
        assert_eq!(g[2].style.color, Rgba::WHITE);
        // 2 行目
        assert_eq!(g[3].x, 100);
        assert_eq!(g[3].style.size, 3);
        assert!(g[3].y > 50);
    }

    /// 帯は両端と上下にだけ余白を持ち、途中では重ならずに接する (半透明の色が二重に塗られない)
    #[test]
    fn bands_pad_only_the_ends() {
        let ctx = Context::new("2000-01-01", 0, rarvs_core::timing::NTSC.field_rate);
        let face = crate::face::vcr(1.0);
        let g = layout("<pos=100,50><bg=black>T</bg><bg=red>C<size=4>R</size></bg> <bg=blue>X</bg>", 2, &ctx, &face);
        let b: Vec<[i32; 4]> = bands(&g, 1.0).into_iter().map(|(r, _)| r).collect();
        assert_eq!(b.len(), 4);
        assert_eq!((b[0][0], b[0][1], b[0][3]), (100 - 4, g[0].y - 4, g[0].y + g[0].height + 4));
        assert_eq!((b[0][2], b[1][2]), (b[1][0], b[2][0]));
        assert_eq!(b[2][2], g[2].x + g[2].advance + 8);
        assert_eq!((b[3][0], b[3][2]), (g[4].x - 4, g[4].x + g[4].advance + 4));
    }

    /// 倍角は送りと高さに効き、大きさの違う字とはベースラインで揃う
    #[test]
    fn stretched_characters() {
        let ctx = Context::new("2000-01-01", 0, rarvs_core::timing::NTSC.field_rate);
        let face = crate::face::open("jiskan16", 0, 0, &square()).unwrap();
        let g = layout("<pos=0,0><width=2><height=2>再</height></width>生<height=2>標</height>\n準", 2, &ctx, &face);
        assert_eq!(g.iter().map(|g| (g.x, g.y, g.advance, g.height)).collect::<Vec<_>>(), [
            (0, 0, 48, 48),
            (48, 21, 24, 24),
            (72, 0, 24, 48),
            (0, 72, 24, 24),
        ]);
        let g = layout("<height=x>A</width>", 2, &ctx, &face);
        assert_eq!(g.iter().map(|g| g.ch).collect::<String>(), "<height=x>A");
    }

    /// 字間は行の終わりには付かず、行間は次の行だけを動かす
    #[test]
    fn letter_and_line_spacing() {
        let ctx = Context::new("2000-01-01", 0, rarvs_core::timing::NTSC.field_rate);
        let face = crate::face::open("jiskan24", 0, 0, &square()).unwrap();
        let xy = |s: &str| layout(s, 2, &ctx, &face).iter().map(|g| (g.x, g.y)).collect::<Vec<_>>();
        assert_eq!(xy("<pos=100,0><align=right>再生\n標"), [(52, 0), (76, 0), (76, 36)]);
        assert_eq!(xy("<pos=100,0><align=right><spacing=8><leading=4>再生\n標"), [(40, 0), (76, 0), (76, 42)]);
        assert_eq!(xy("<pos=0,0><width=2><spacing=-2>再生"), [(0, 0), (42, 0)]);
    }

    #[test]
    fn align_right() {
        let ctx = Context::new("2000-01-01", 0, rarvs_core::timing::NTSC.field_rate);
        let g = layout("<pos=700,0><align=right>AB", 2, &ctx, &Face::default());
        // 幅 = 2 文字 * 24 - 字間 4 = 44
        assert_eq!(g[0].x, 700 - 44);
    }
}
