//! デッキの画面設定メニュー。どの項目を選んでいるかと、描く文字だけを持つ。値を変えるのは [`crate::deck`]。
//!
//! 文字は RARVS に内蔵のドットフォントで描く。日本語は、操作ガイドで選んだほうの、半角カナか漢字 (jiskan16) で書く。年は '87、時間は 01h23m45s の形にする。
//! 濁点と半濁点も 1 文字ぶんの幅を取る。

use crate::library::{Format, SLOTS};
use crate::words::{caption, kanji};
use rarvs_ntsc::params::Params;
use rarvs_tape::deck::TapeSpeed;
use serde::{Deserialize, Serialize};

/// 項目の名前と値の、左端 [画素]。字の幅は字ごとに違うので、空白ではそろえない
const NAME: usize = 85;
const VALUE: usize = 318;
/// 触らないまま放っておくと閉じる [フィールド]
const LIMIT: u32 = 60 * 60;
/// 画質の値の幅 (-10..10)
const RANGE: i32 = 10;
/// 新品のテープの傷みが最大になるまでの再生時間の選択肢 [分]
const LIFE: [u32; 11] = [5, 10, 30, 60, 120, 180, 300, 600, 1200, 3000, 6000];
const NOISE: [(&str, &str, &str); 4] = [("ｷﾘ", "切", "OFF"), ("ｼﾞｬｸ", "弱", "LOW"), ("ﾁｭｳ", "中", "MID"), ("ｷｮｳ", "強", "HIGH")];

/// テープを替えても変わらない設定。`settings.json` に置く
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub brightness: i32,
    pub contrast: i32,
    pub color: i32,
    pub tint: i32,
    pub sharpness: i32,
    /// ノイズ低減 (0 = 切、3 = 強)
    pub noise: i32,
    pub auto_tracking: bool,
    /// カセットを入れたら、そのまま再生を始める (つめの折れたテープだけ)
    pub auto_play: bool,
    /// 再生した信号の、ラインごとの時間のずれを直す (TBC)
    pub tbc: bool,
    /// 新品のテープの傷みが最大になるまでの再生時間 [分]
    pub tape_life: u32,
    /// 棚に置く、録画できるテープの本数
    pub blanks: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { brightness: 0, contrast: 0, color: 0, tint: 0, sharpness: 0, noise: 0, auto_tracking: true, auto_play: true, tbc: false, tape_life: 1200, blanks: 5 }
    }
}

impl Settings {
    /// テープの状態から作った設定に、画質の調整を足す
    pub fn apply(&self, p: &mut Params) {
        let v = |n: i32| n.clamp(-RANGE, RANGE) as f32;
        let d = &mut p.decoder;
        d.brightness += v(self.brightness) * 0.02;
        d.contrast *= 1.0 + v(self.contrast) * 0.04;
        d.saturation *= 1.0 + v(self.color) * 0.1;
        d.hue_deg += v(self.tint) * 3.0;
        let noise = self.noise.clamp(0, NOISE.len() as i32 - 1) as f32 / (NOISE.len() - 1) as f32;
        // 走査線間の YNR も掛けると、1 フィールドの時間に収まりにくい
        d.dnr_strength = noise * 0.8;
        // 量子化の処理まで入れると 1 フィールドの時間に収まりにくい
        d.nr_bits = 0;
        p.tape.sharpness_db += v(self.sharpness) * 0.8;
        p.deck.auto_tracking = self.auto_tracking;
        p.tbc.enabled = self.tbc;
    }

    /// 配信モードの画面で選んだ、画質と TBC の値を写す。ほかの項目は変えない
    pub fn adopt(&mut self, to: Self) {
        let v = |n: i32| n.clamp(-RANGE, RANGE);
        *self = Self {
            brightness: v(to.brightness),
            contrast: v(to.contrast),
            color: v(to.color),
            tint: v(to.tint),
            sharpness: v(to.sharpness),
            noise: to.noise.clamp(0, NOISE.len() as i32 - 1),
            tbc: to.tbc,
            ..*self
        };
    }

    /// 項目の値を `dir` だけ動かす。画質と TBC、テープの寿命と本数の項目でなければ何もしない
    pub fn change(&mut self, item: Item, dir: i32) {
        if item == Item::Tbc {
            self.tbc = !self.tbc;
            return;
        }
        if item == Item::TapeLife {
            let next = match dir {
                0 => None,
                1.. => LIFE.iter().find(|m| **m > self.tape_life),
                _ => LIFE.iter().rev().find(|m| **m < self.tape_life),
            };
            self.tape_life = next.copied().unwrap_or(self.tape_life);
            return;
        }
        if item == Item::Blanks {
            self.blanks = self.blanks.saturating_add_signed(dir).clamp(1, SLOTS);
            return;
        }
        let (value, low, high) = match item {
            Item::Brightness => (&mut self.brightness, -RANGE, RANGE),
            Item::Contrast => (&mut self.contrast, -RANGE, RANGE),
            Item::Color => (&mut self.color, -RANGE, RANGE),
            Item::Tint => (&mut self.tint, -RANGE, RANGE),
            Item::Sharpness => (&mut self.sharpness, -RANGE, RANGE),
            Item::Noise => (&mut self.noise, 0, NOISE.len() as i32 - 1),
            Item::Standard => return *self = Self { auto_tracking: self.auto_tracking, auto_play: self.auto_play, tbc: self.tbc, tape_life: self.tape_life, blanks: self.blanks, ..Self::default() },
            _ => return,
        };
        *value = (*value + dir).clamp(low, high);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Open(Page),
    Brightness,
    Contrast,
    Color,
    Tint,
    Sharpness,
    Noise,
    /// 画質を標準に戻す
    Standard,
    AutoTracking,
    Tracking,
    AutoPlay,
    Tbc,
    TapeLife,
    /// 録画できるテープの本数
    Blanks,
    Wear,
    Year,
    Format,
    Speed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Picture,
    Tracking,
    Deck,
    Tape,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Main => caption("ﾒﾆｭｰ", "メニュー", "MENU"),
            Page::Picture => caption("ｶﾞｼﾂ", "画質", "PICTURE"),
            Page::Tracking => caption("ﾄﾗｯｷﾝｸﾞ", "トラッキング", "TRACKING"),
            Page::Deck => caption("ﾃﾞｯｷ", "デッキ", "DECK"),
            Page::Tape => caption("ﾃｰﾌﾟ", "テープ", "TAPE"),
        }
    }

    fn items(self) -> &'static [Item] {
        match self {
            Page::Main => &[Item::Open(Page::Picture), Item::Open(Page::Tracking), Item::Open(Page::Deck), Item::Open(Page::Tape)],
            Page::Picture => {
                &[Item::Brightness, Item::Contrast, Item::Color, Item::Tint, Item::Sharpness, Item::Noise, Item::Standard]
            }
            Page::Tracking => &[Item::AutoTracking, Item::Tracking],
            Page::Deck => &[Item::AutoPlay, Item::Tbc, Item::TapeLife, Item::Blanks],
            Page::Tape => &[Item::Wear, Item::Year, Item::Format, Item::Speed],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Back,
    Enter,
}

/// ボタンを押した結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Stay,
    Close,
    /// 項目の値を動かす。0 は決定ボタン
    Change(Item, i32),
}

/// 項目の値を書くのに要るもの
pub struct Values {
    pub settings: Settings,
    /// 手動のトラッキング (-1..1)
    pub tracking: f32,
    /// 入っているテープの傷みと、録画した年、種類、録画の速さ
    pub tape: Option<(f32, i32, Format, TapeSpeed)>,
}

/// カセットの種類の表示
pub fn format_name(format: Format) -> &'static str {
    match format {
        Format::Vhs => "VHS",
        Format::Svhs => "S-VHS",
    }
}

/// 録画の速さの表示
pub fn speed_name(speed: TapeSpeed) -> &'static str {
    match speed {
        TapeSpeed::Sp => caption("SP", "標準", "SP"),
        TapeSpeed::Lp => caption("LP", "2倍", "LP"),
        TapeSpeed::Ep => caption("EP", "3倍", "EP"),
    }
}

/// 動作や題の字。漢字では、RARVS の OSD のプリセット「据え置きデッキ (漢字)」と同じく、縦長にして字間を空ける
pub fn heading(text: &str) -> String {
    if kanji() { format!("<height=1.3><spacing=3>{text}</spacing></height>") } else { text.to_owned() }
}

pub struct Menu {
    page: Page,
    row: usize,
    left: u32,
}

/// トラッキングの目盛り
pub fn tracking_bar(at: f32) -> String {
    let at = ((at + 1.0) * 10.0).round() as usize;
    (0..21).map(|i| if i == at { '■' } else { '-' }).collect()
}

impl Menu {
    pub fn open() -> Self {
        Self { page: Page::Main, row: 0, left: LIMIT }
    }

    pub fn press(&mut self, key: Key) -> Action {
        self.left = LIMIT;
        let items = self.page.items();
        let item = items[self.row];
        match (key, item) {
            (Key::Up, _) => self.row = (self.row + items.len() - 1) % items.len(),
            (Key::Down, _) => self.row = (self.row + 1) % items.len(),
            (Key::Back, _) if self.page == Page::Main => return Action::Close,
            (Key::Back, _) => {
                // 開いた項目に戻る
                self.row = Page::Main.items().iter().position(|i| *i == Item::Open(self.page)).unwrap_or(0);
                self.page = Page::Main;
            }
            (Key::Enter | Key::Right, Item::Open(page)) => (self.page, self.row) = (page, 0),
            (Key::Left | Key::Right, Item::Standard) => {}
            (Key::Left, _) => return Action::Change(item, -1),
            (Key::Right, _) => return Action::Change(item, 1),
            (Key::Enter, _) => return Action::Change(item, 0),
        }
        Action::Stay
    }

    /// 1 フィールド進める。放っておかれて閉じるなら偽
    pub fn step(&mut self) -> bool {
        self.left -= 1;
        self.left > 0
    }

    /// 映像に重ねる文字 (マークアップ)
    pub fn draw(&self, v: &Values) -> String {
        let mut out = String::from("<edge=black>");
        let mut put = |y: usize, text: &str| out += &format!("<pos=64,{y}>{text}\n");
        put(52, &heading(self.page.title()));
        let mut y = 104;
        for (i, item) in self.page.items().iter().enumerate() {
            let (name, value) = row(*item, v);
            let text = format!("<pos={NAME},{y}>{name}<pos={VALUE},{y}>{value}");
            put(y, &if i == self.row { format!("<color=yellow>▶{text}</color>") } else { text });
            y += 38;
            if *item == Item::Tracking {
                put(y, &format!("<pos={NAME},{y}>{}", tracking_bar(v.tracking)));
            }
        }
        put(404, if self.page == Page::Main { caption("OK:ｹｯﾃｲ  BACK:ｵﾜﾘ", "OK:決定  BACK:終了", "OK:SELECT  BACK:EXIT") } else { caption("◀ ▶:ﾁｮｳｾｲ BACK:ﾒﾆｭｰ", "◀ ▶:調整 BACK:メニュー", "◀ ▶:ADJUST BACK:MENU") });
        out + "</edge>"
    }
}

fn row(item: Item, v: &Values) -> (&'static str, String) {
    let s = &v.settings;
    let level = |n: i32| if n == 0 { "0".to_owned() } else { format!("{n:+}") };
    let on = |v: bool| if v { caption("ｲﾘ", "入", "ON") } else { caption("ｷﾘ", "切", "OFF") }.to_owned();
    match item {
        Item::Open(page) => (page.title(), String::new()),
        Item::Brightness => (caption("ｱｶﾙｻ", "明るさ", "BRIGHTNESS"), level(s.brightness)),
        Item::Contrast => (caption("ｺﾝﾄﾗｽﾄ", "コントラスト", "CONTRAST"), level(s.contrast)),
        Item::Color => (caption("ｲﾛﾉｺｻ", "色の濃さ", "COLOR"), level(s.color)),
        Item::Tint => (caption("ｲﾛｱｲ", "色合い", "TINT"), level(s.tint)),
        Item::Sharpness => (caption("ｼｬｰﾌﾟﾈｽ", "シャープネス", "SHARPNESS"), level(s.sharpness)),
        Item::Noise => {
            let (kana, full, en) = NOISE[s.noise.clamp(0, NOISE.len() as i32 - 1) as usize];
            (caption("ﾉｲｽﾞｼﾞｮｷｮ", "ノイズ除去", "NOISE CUT"), caption(kana, full, en).to_owned())
        }
        Item::Standard => (caption("ﾋｮｳｼﾞｭﾝ", "標準", "STANDARD"), "(OK)".to_owned()),
        Item::AutoTracking => (caption("ﾓｰﾄﾞ", "モード", "MODE"), if s.auto_tracking { caption("ｼﾞﾄﾞｳ", "自動", "AUTO") } else { caption("ｼｭﾄﾞｳ", "手動", "MANUAL") }.to_owned()),
        Item::Tracking => (caption("ﾁｮｳｾｲ", "調整", "ADJUST"), level((v.tracking * 20.0).round() as i32)),
        Item::AutoPlay => (caption("ｼﾞﾄﾞｳｻｲｾｲ", "自動再生", "AUTO PLAY"), on(s.auto_play)),
        Item::Tbc => ("TBC", on(s.tbc)),
        Item::TapeLife => (caption("ﾃｰﾌﾟｼﾞｭﾐｮｳ", "テープ寿命", "TAPE LIFE"), format!("{} {}", s.tape_life, caption("ﾌﾝ", "分", "MIN"))),
        Item::Blanks => (caption("ﾛｸｶﾞﾃｰﾌﾟ", "録画テープ", "REC TAPES"), s.blanks.to_string()),
        Item::Wear => (caption("ｲﾀﾐ", "傷み", "DAMAGE"), v.tape.map_or("--".to_owned(), |t| format!("{:.0}%", t.0))),
        Item::Year => (caption("ﾛｸｶﾞ", "録画年", "YEAR"), v.tape.map_or("'--".to_owned(), |t| format!("'{:02}", t.1 % 100))),
        Item::Format => (caption("ﾌｫｰﾏｯﾄ", "フォーマット", "FORMAT"), v.tape.map_or("--", |t| format_name(t.2)).to_owned()),
        Item::Speed => (caption("ﾃｰﾌﾟｿｸﾄﾞ", "テープ速度", "SPEED"), v.tape.map_or("--", |t| speed_name(t.3)).to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_osd::{face, markup};

    #[test]
    fn keys_walk_the_pages() {
        let mut m = Menu::open();
        assert_eq!(m.press(Key::Up), Action::Stay);
        assert_eq!(m.press(Key::Enter), Action::Stay);
        assert_eq!(m.press(Key::Down), Action::Stay);
        assert_eq!(m.press(Key::Left), Action::Change(Item::Year, -1), "上で最後の項目に回り、TAPE が開く");
        assert_eq!(m.press(Key::Back), Action::Stay);
        assert_eq!((m.page, m.row), (Page::Main, 3));
        assert_eq!(m.press(Key::Back), Action::Close);
    }

    #[test]
    fn an_abandoned_menu_closes() {
        let mut m = Menu::open();
        assert_eq!((1..).take_while(|_| m.step()).count() as u32, LIMIT - 1);
    }

    #[test]
    fn values_stay_in_range_and_reset() {
        let mut s = Settings { auto_tracking: false, ..Settings::default() };
        (0..20).for_each(|_| s.change(Item::TapeLife, 1));
        assert_eq!(s.tape_life, 6000);
        (0..20).for_each(|_| s.change(Item::TapeLife, -1));
        assert_eq!(s.tape_life, 5);
        (0..30).for_each(|_| s.change(Item::Color, -1));
        (0..30).for_each(|_| s.change(Item::Noise, 1));
        assert_eq!((s.color, s.noise), (-10, 3));
        let mut p = Params::default();
        s.apply(&mut p);
        assert!(p.decoder.saturation.abs() < 1e-6 && !p.deck.auto_tracking);
        assert!(!p.tbc.enabled);
        s.change(Item::Tbc, 1);
        s.apply(&mut p);
        assert!(p.tbc.enabled);
        s.change(Item::Standard, 0);
        assert_eq!(s, Settings { auto_tracking: false, tbc: true, tape_life: 5, ..Settings::default() });
    }

    /// どの行も画面に余裕をもって収まり、名前が値に重ならない。内蔵の書体にある字だけを使う
    #[test]
    fn rows_fit_the_screen() {
        let face = face::vcr(rarvs_ntsc::timing::NTSC.sample_aspect());
        let ctx = markup::Context::new("", 0, 60.0);
        let v = Values { settings: Settings { contrast: -10, tape_life: 6000, ..Settings::default() }, tracking: -1.0, tape: Some((100.0, 1999, Format::Svhs, TapeSpeed::Ep)) };
        let pages = [Page::Main, Page::Picture, Page::Tracking, Page::Deck, Page::Tape];
        let full = face::vcr_kanji(rarvs_ntsc::timing::NTSC.sample_aspect());
        for ((japanese, kanji), page) in [(false, false), (true, false), (true, true)].into_iter().flat_map(|l| pages.map(|p| (l, p))) {
            crate::words::TESTING.set(japanese);
            crate::words::TESTING_KANJI.set(kanji);
            let face = if kanji { &full } else { &face };
            let text = Menu { page, row: 0, left: 1 }.draw(&v);
            let glyphs = markup::layout(&text, 2, &ctx, face);
            for (g, next) in glyphs.iter().zip(glyphs.iter().skip(1).map(Some).chain([None])) {
                assert!(face.has(g.ch) && g.ch != '<', "{} {text}", g.ch);
                let end = next.filter(|n| n.y == g.y).map_or(754 - 64, |n| n.x);
                assert!(g.x + g.advance <= end, "{} {text}", g.ch);
            }
        }
    }
}
