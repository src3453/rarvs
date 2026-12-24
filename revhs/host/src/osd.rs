//! デッキの画面設定メニュー。どの項目を選んでいるかと、描く文字だけを持つ。値を変えるのは [`crate::deck`]。

use rarvs_ntsc::params::Params;
use rarvs_tape::deck::TapeSpeed;
use serde::{Deserialize, Serialize};

/// 触らないまま放っておくと閉じる [フィールド]
const LIMIT: u32 = 60 * 60;
/// 画質の値の幅 (-10..10)
const RANGE: i32 = 10;
/// 新品のテープの傷みが最大になるまでの再生時間の選択肢 [分]
const LIFE: [u32; 11] = [5, 10, 30, 60, 120, 180, 300, 600, 1200, 3000, 6000];
const NOISE: [&str; 4] = ["OFF", "LOW", "MID", "HIGH"];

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
    /// 新品のテープの傷みが最大になるまでの再生時間 [分]
    pub tape_life: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { brightness: 0, contrast: 0, color: 0, tint: 0, sharpness: 0, noise: 0, auto_tracking: true, auto_play: true, tape_life: 1200 }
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
        // 量子化すると色差の 0 がわずかにずれて、暗い所が紫に寄る。処理も 1 フィールドに収まらなくなる
        d.nr_bits = 0;
        p.tape.sharpness_db += v(self.sharpness) * 0.8;
        p.deck.auto_tracking = self.auto_tracking;
    }

    /// 項目の値を `dir` だけ動かす。画質とテープの寿命の項目でなければ何もしない
    pub fn change(&mut self, item: Item, dir: i32) {
        if item == Item::TapeLife {
            let next = match dir {
                0 => None,
                1.. => LIFE.iter().find(|m| **m > self.tape_life),
                _ => LIFE.iter().rev().find(|m| **m < self.tape_life),
            };
            self.tape_life = next.copied().unwrap_or(self.tape_life);
            return;
        }
        let (value, low, high) = match item {
            Item::Brightness => (&mut self.brightness, -RANGE, RANGE),
            Item::Contrast => (&mut self.contrast, -RANGE, RANGE),
            Item::Color => (&mut self.color, -RANGE, RANGE),
            Item::Tint => (&mut self.tint, -RANGE, RANGE),
            Item::Sharpness => (&mut self.sharpness, -RANGE, RANGE),
            Item::Noise => (&mut self.noise, 0, NOISE.len() as i32 - 1),
            Item::Standard => return *self = Self { auto_tracking: self.auto_tracking, auto_play: self.auto_play, tape_life: self.tape_life, ..Self::default() },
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
    TapeLife,
    Wear,
    Year,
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
            Page::Main => "MENU",
            Page::Picture => "PICTURE",
            Page::Tracking => "TRACKING",
            Page::Deck => "DECK",
            Page::Tape => "TAPE",
        }
    }

    fn items(self) -> &'static [Item] {
        match self {
            Page::Main => &[Item::Open(Page::Picture), Item::Open(Page::Tracking), Item::Open(Page::Deck), Item::Open(Page::Tape)],
            Page::Picture => {
                &[Item::Brightness, Item::Contrast, Item::Color, Item::Tint, Item::Sharpness, Item::Noise, Item::Standard]
            }
            Page::Tracking => &[Item::AutoTracking, Item::Tracking],
            Page::Deck => &[Item::AutoPlay, Item::TapeLife],
            Page::Tape => &[Item::Wear, Item::Year, Item::Speed],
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
    /// 入っているテープの傷みと、録画した年と速さ
    pub tape: Option<(f32, i32, TapeSpeed)>,
}

/// 録画の速さの表示
pub fn speed_name(speed: TapeSpeed) -> &'static str {
    match speed {
        TapeSpeed::Sp => "SP",
        TapeSpeed::Lp => "LP",
        TapeSpeed::Ep => "EP",
    }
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
        match key {
            Key::Up => self.row = (self.row + items.len() - 1) % items.len(),
            Key::Down => self.row = (self.row + 1) % items.len(),
            Key::Back if self.page == Page::Main => return Action::Close,
            Key::Back => {
                // 開いた項目に戻る
                self.row = Page::Main.items().iter().position(|i| *i == Item::Open(self.page)).unwrap_or(0);
                self.page = Page::Main;
            }
            Key::Enter | Key::Right if let Item::Open(page) = item => (self.page, self.row) = (page, 0),
            Key::Left | Key::Right if item == Item::Standard => {}
            Key::Left => return Action::Change(item, -1),
            Key::Right => return Action::Change(item, 1),
            Key::Enter => return Action::Change(item, 0),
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
        put(52, self.page.title());
        let mut y = 104;
        for (i, item) in self.page.items().iter().enumerate() {
            let (name, value) = row(*item, v);
            let text = if i == self.row { format!("<color=yellow>▶{name:<11}{value}</color>") } else { format!(" {name:<11}{value}") };
            put(y, &text);
            y += 38;
            if *item == Item::Tracking {
                put(y, &format!(" {}", tracking_bar(v.tracking)));
            }
        }
        put(404, if self.page == Page::Main { "OK:SELECT  BACK:EXIT" } else { "◀ ▶:ADJUST BACK:MENU" });
        out + "</edge>"
    }
}

fn row(item: Item, v: &Values) -> (&'static str, String) {
    let s = &v.settings;
    let level = |n: i32| if n == 0 { "0".to_owned() } else { format!("{n:+}") };
    match item {
        Item::Open(page) => (page.title(), String::new()),
        Item::Brightness => ("BRIGHTNESS", level(s.brightness)),
        Item::Contrast => ("CONTRAST", level(s.contrast)),
        Item::Color => ("COLOR", level(s.color)),
        Item::Tint => ("TINT", level(s.tint)),
        Item::Sharpness => ("SHARPNESS", level(s.sharpness)),
        Item::Noise => ("NOISE CUT", NOISE[s.noise.clamp(0, NOISE.len() as i32 - 1) as usize].to_owned()),
        Item::Standard => ("STANDARD", "(OK)".to_owned()),
        Item::AutoTracking => ("MODE", if s.auto_tracking { "AUTO" } else { "MANUAL" }.to_owned()),
        Item::Tracking => ("ADJUST", level((v.tracking * 20.0).round() as i32)),
        Item::AutoPlay => ("AUTO PLAY", if s.auto_play { "ON" } else { "OFF" }.to_owned()),
        Item::TapeLife => ("TAPE LIFE", format!("{} MIN", s.tape_life)),
        Item::Wear => ("DAMAGE", v.tape.map_or("--".to_owned(), |t| format!("{:.0}%", t.0))),
        Item::Year => ("YEAR", v.tape.map_or("----".to_owned(), |t| t.1.to_string())),
        Item::Speed => ("SPEED", v.tape.map_or("--", |t| speed_name(t.2)).to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        s.change(Item::Standard, 0);
        assert_eq!(s, Settings { auto_tracking: false, tape_life: 5, ..Settings::default() });
    }

    /// 一番長い行も、画面 (754 画素。1 文字 28 画素) に収まる
    #[test]
    fn rows_fit_the_screen() {
        let v = Values { settings: Settings { contrast: -10, tape_life: 6000, ..Settings::default() }, tracking: -1.0, tape: Some((100.0, 1999, TapeSpeed::Ep)) };
        for page in [Page::Main, Page::Picture, Page::Tracking, Page::Deck, Page::Tape] {
            let text = Menu { page, row: 0, left: 1 }.draw(&v);
            for line in text.lines() {
                let mut inside = false;
                let shown = line.chars().filter(|c| { let tag = inside || *c == '<'; inside = tag && *c != '>'; !tag }).count();
                assert!(shown <= 22, "{line}");
            }
        }
    }
}
