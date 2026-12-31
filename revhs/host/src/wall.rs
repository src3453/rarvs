//! 壁の箱。外部の映像を選んで、デッキの裏の入力端子 (LINE IN) へ線で送る。
//!
//! 種類のボタンで選べる入力を探し、上下で選んで ENTER で決める。液晶の文字は画面側が描く。

use crate::feed::{self, Entry, Feed, Kind, Live, Trouble};
use crate::tv::{CHATTER_FIELDS, touching};
use rarvs_ntsc::RgbFrame;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, mpsc};

/// 選びかけのまま放っておくと、映しているものの表示に戻る [フィールド]
const CHOOSE_FIELDS: u32 = 60 * 20;
/// 選んでいるあいだに探し直す間隔 [フィールド]
const RESCAN_FIELDS: u32 = 60 * 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallButton {
    Camera,
    Window,
    Ndi,
    Spout,
    Up,
    Down,
    Enter,
    Off,
    Sound,
    /// 選ぶのをやめる
    Cancel,
}

impl WallButton {
    fn kind(self) -> Option<Kind> {
        Some(match self {
            WallButton::Camera => Kind::Camera,
            WallButton::Window => Kind::Window,
            WallButton::Ndi => Kind::Ndi,
            WallButton::Spout => Kind::Spout,
            _ => return None,
        })
    }
}

/// 液晶とランプに出すもの
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WallStatus {
    /// 液晶に出している種類。何も選んでいなければ None
    pub kind: Option<Kind>,
    /// 選んでいる途中か。違えば、映しているものを出している
    pub choosing: bool,
    pub name: Option<String>,
    /// 選んでいる途中の、何番目か (1 から) と全部の数
    pub index: usize,
    pub count: usize,
    /// 選んでいる途中の、見つかった入力の名前
    pub names: Vec<String>,
    /// まだ一覧が届いていない
    pub scanning: bool,
    pub trouble: Option<Trouble>,
    /// 映しているものの種類と、その様子
    pub source: Option<Kind>,
    pub live: Option<Live>,
    pub sound: bool,
    /// 線が、デッキの裏にささっている
    pub wire: bool,
}

type Found = Result<Vec<Entry>, Trouble>;

struct Choice {
    kind: Kind,
    /// None なら、最初の一覧を待っている
    found: Option<Found>,
    at: usize,
    scan: Option<mpsc::Receiver<Found>>,
    /// 最後にボタンを押してからと、最後に一覧が届いてから
    idle: u32,
    age: u32,
}

impl Choice {
    fn entries(&self) -> &[Entry] {
        self.found.as_ref().and_then(|f| f.as_ref().ok()).map_or(&[], |v| v)
    }
}

pub struct Wall {
    list: fn(Kind) -> Found,
    choice: Option<Choice>,
    source: Option<(Kind, Entry, Feed)>,
    sound: bool,
    wire: bool,
    /// 線の接点が落ち着くまで [フィールド]
    loose: u32,
    /// 選びかけのまま放っておいても、選び続ける
    pub patient: bool,
}

impl Wall {
    pub fn new() -> Self {
        Self::with_list(feed::list)
    }

    fn with_list(list: fn(Kind) -> Found) -> Self {
        Self {
            list,
            choice: None,
            source: None,
            sound: true,
            // 裏の端子は普段は見えないので、はじめからさしておく
            wire: true,
            loose: 0,
            patient: false,
        }
    }

    fn scan(&self, kind: Kind) -> mpsc::Receiver<Found> {
        let (tx, rx) = mpsc::channel();
        let list = self.list;
        std::thread::spawn(move || tx.send(list(kind)));
        rx
    }

    fn choose(&mut self, kind: Kind) {
        let scan = Some(self.scan(kind));
        self.choice = Some(Choice { kind, found: None, at: 0, scan, idle: 0, age: 0 });
    }

    pub fn press(&mut self, b: WallButton) {
        if let Some(c) = &mut self.choice {
            c.idle = 0;
        }
        if let Some(kind) = b.kind() {
            // 同じ種類をもう一度押すと、次へ送る
            return if self.choice.as_ref().is_some_and(|c| c.kind == kind) { self.turn(1) } else { self.choose(kind) };
        }
        match b {
            WallButton::Up => self.turn(-1),
            WallButton::Down => self.turn(1),
            WallButton::Enter => {
                let Some(c) = &self.choice else { return };
                let Some(entry) = c.entries().get(c.at).cloned() else { return };
                let kind = c.kind;
                self.choice = None;
                let same = |(k, e, f): &(Kind, Entry, Feed)| *k == kind && e.same(&entry) && matches!(f.live(), Live::On | Live::Waiting);
                if !self.source.as_ref().is_some_and(same) {
                    // 同じカメラを開き直せるように、前のものを先に止める
                    self.source = None;
                    self.source = Some((kind, entry.clone(), Feed::start(kind, entry)));
                }
            }
            WallButton::Off => self.off(),
            WallButton::Sound => self.sound = !self.sound,
            WallButton::Cancel => self.choice = None,
            _ => {}
        }
    }

    /// 一覧から直接選んで決める。並びは探し直すたびに変わるので、名前が合わなければ名前のほうで探す
    pub fn pick(&mut self, at: usize, name: &str) -> bool {
        let Some(c) = &mut self.choice else { return false };
        let found = c.entries();
        let exact = found.get(at).is_some_and(|e| e.name == name).then_some(at);
        let Some(at) = exact.or_else(|| found.iter().position(|e| e.name == name)) else { return false };
        c.at = at;
        self.press(WallButton::Enter);
        true
    }

    /// 入力を切る。カメラも放す
    pub fn off(&mut self) {
        self.choice = None;
        self.source = None;
    }

    fn turn(&mut self, by: isize) {
        match (&mut self.choice, &self.source) {
            (Some(c), _) => {
                let n = c.entries().len() as isize;
                if n > 0 {
                    c.at = (c.at as isize + by).rem_euclid(n) as usize;
                }
            }
            // 映しているものと同じ種類から選び直す
            (None, Some((kind, ..))) => self.choose(*kind),
            (None, None) => {}
        }
    }

    /// 線をデッキにさす・抜く
    pub fn plug(&mut self, on: bool) {
        if self.wire != on {
            (self.wire, self.loose) = (on, CHATTER_FIELDS);
        }
    }

    pub fn step(&mut self) {
        self.loose = self.loose.saturating_sub(1);
        let Some(c) = &mut self.choice else { return };
        c.idle += 1;
        c.age += 1;
        if let Some(found) = c.scan.as_ref().and_then(|rx| rx.try_recv().ok()) {
            // 並びが変わっても、選んでいたものから動かさない
            let was = match &c.found {
                Some(_) => c.entries().get(c.at).cloned(),
                None => self.source.as_ref().filter(|s| s.0 == c.kind).map(|s| s.1.clone()),
            };
            c.found = Some(found);
            let last = c.entries().len().saturating_sub(1);
            c.at = was.and_then(|w| c.entries().iter().position(|e| e.same(&w))).unwrap_or(c.at.min(last));
            (c.scan, c.age) = (None, 0);
        }
        if c.idle >= CHOOSE_FIELDS && !self.patient {
            self.choice = None;
        } else if c.scan.is_none() && c.age >= RESCAN_FIELDS && c.kind != Kind::Camera {
            // カメラは、一覧を作るたびに ffmpeg が全部の機器に触るので、探し直さない
            let kind = c.kind;
            let scan = self.scan(kind);
            self.choice.as_mut().unwrap().scan = Some(scan);
        }
    }

    /// 線の先に届く映像と音声。何も選んでいないか、線が抜けていれば None。
    /// 使わないときも毎回呼んで、音声の遅れを溜めない
    pub fn send(&mut self, sound: &mut [f32]) -> Option<Arc<RgbFrame>> {
        match &mut self.source {
            Some((_, _, feed)) => feed.sound(sound),
            None => sound.fill(0.0),
        }
        if !self.sound || !self.wire {
            sound.fill(0.0);
        }
        self.source.as_ref().and_then(|s| s.2.frame()).filter(|_| touching(self.loose, self.wire))
    }

    pub fn status(&self) -> WallStatus {
        let source = self.source.as_ref();
        let mut s = WallStatus {
            kind: source.map(|s| s.0),
            choosing: false,
            name: source.map(|s| s.1.name.clone()),
            index: 0,
            count: 0,
            names: Vec::new(),
            scanning: false,
            trouble: None,
            source: source.map(|s| s.0),
            live: source.map(|s| s.2.live()),
            sound: self.sound,
            wire: self.wire,
        };
        if let Some(c) = &self.choice {
            let here = c.entries().get(c.at);
            s.kind = Some(c.kind);
            s.choosing = true;
            s.name = here.map(|e| e.name.clone());
            s.index = here.map_or(0, |_| c.at + 1);
            s.count = c.entries().len();
            s.names = c.entries().iter().map(|e| e.name.clone()).collect();
            s.scanning = c.found.is_none();
            s.trouble = c.found.as_ref().and_then(|f| f.as_ref().err().copied());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn entry(name: &str) -> Entry {
        Entry { name: name.into(), handle: 0 }
    }

    /// 一覧が届くまで進める
    fn settle(w: &mut Wall) {
        let t = Instant::now();
        while w.status().scanning {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
            w.step();
        }
    }

    #[test]
    fn buttons_walk_the_list() {
        let mut w = Wall::with_list(|k| match k {
            Kind::Spout => Ok(vec![entry("a"), entry("b"), entry("c")]),
            Kind::Ndi => Err(Trouble::Runtime),
            _ => Ok(vec![]),
        });
        w.press(WallButton::Up);
        w.press(WallButton::Enter);
        assert_eq!(w.status().kind, None, "種類を選ぶまで何も起きない");
        w.press(WallButton::Ndi);
        assert!(w.status().scanning);
        settle(&mut w);
        assert_eq!(w.status().trouble, Some(Trouble::Runtime));
        w.press(WallButton::Spout);
        settle(&mut w);
        let at = |w: &Wall| (w.status().name.unwrap(), w.status().index, w.status().count);
        assert_eq!(at(&w), ("a".into(), 1, 3));
        w.press(WallButton::Up);
        assert_eq!(at(&w), ("c".into(), 3, 3));
        w.press(WallButton::Spout);
        w.press(WallButton::Down);
        assert_eq!(at(&w), ("b".into(), 2, 3));
        w.press(WallButton::Enter);
        let s = w.status();
        assert_eq!((s.choosing, s.source, s.name.as_deref()), (false, Some(Kind::Spout), Some("b")));
        // 選び直すときは、映しているものから始まる
        w.press(WallButton::Down);
        settle(&mut w);
        assert_eq!(at(&w), ("b".into(), 2, 3));
        (0..CHOOSE_FIELDS).for_each(|_| w.step());
        assert!(!w.status().choosing, "放っておくと戻る");
        w.press(WallButton::Off);
        assert_eq!((w.status().source, w.status().kind), (None, None));
    }

    #[test]
    fn a_name_can_be_picked_from_the_list() {
        let mut w = Wall::with_list(|_| Ok(vec![entry("a"), entry("b"), entry("c")]));
        assert!(!w.pick(0, "a"), "種類を選ぶ前");
        w.patient = true;
        w.press(WallButton::Spout);
        settle(&mut w);
        assert_eq!(w.status().names, ["a", "b", "c"]);
        (0..CHOOSE_FIELDS).for_each(|_| w.step());
        assert!(w.status().choosing);
        settle(&mut w);
        assert!(!w.pick(1, "消えた"));
        assert!(w.pick(0, "c"), "並びが変わっても、名前で選ぶ");
        let s = w.status();
        assert_eq!((s.choosing, s.name.as_deref()), (false, Some("c")));
        w.press(WallButton::Spout);
        w.press(WallButton::Cancel);
        assert!(!w.status().choosing && w.status().source.is_some());
    }

    /// GPU が必要: 実際の送信元を選んで、デッキに届く絵になるまで
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn spout_reaches_the_deck() {
        use rarvs_livein::{Sink, VideoInfo, spout::Sender};
        let mut tx = Sender::create("reVHS wall test").unwrap();
        let info = VideoInfo { width: 1280, height: 720, aspect: (16, 9), rate: (60, 1) };
        let red = [220u8, 30, 30, 255].repeat(1280 * 720);
        tx.video(&info, &red).unwrap();
        let mut w = Wall::new();
        w.press(WallButton::Spout);
        settle(&mut w);
        while w.status().name != Some(tx.name()) {
            assert!(w.status().count > 0);
            w.press(WallButton::Down);
        }
        w.press(WallButton::Enter);
        let t = Instant::now();
        while w.status().live != Some(Live::On) {
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", w.status());
            tx.video(&info, &red).unwrap();
            std::thread::sleep(Duration::from_millis(16));
        }
        let mut sound = vec![0.0; 1600];
        let f = w.send(&mut sound).unwrap();
        let p = &f.data[(f.height / 2 * f.width + f.width / 2) * 3..][..3];
        assert!(p[0] > 150 && p[1] < 90 && p[2] < 90, "{p:?}");
        w.plug(false);
        (0..CHATTER_FIELDS).for_each(|_| w.step());
        assert!(w.send(&mut sound).is_none(), "線を抜けば届かない");
    }
}
