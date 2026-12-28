//! ページの進行役。デッキの動作などの合図 ([`Signals`]) と、ページの条件 ([`OsdWhen`])・スクリプト・手動の操作から、
//! いま出すページと、その出かかり具合 ([`Playout`]) を決める。描くのは [`crate::OsdScene`]。
//!
//! 時間は [`Director::drive`] / [`Director::follow`] に渡した秒数だけ進む。合図には映像の方式もデッキの仕組みも出てこないので、
//! OSD のほか、テロップや時計の送出にも使える。

use crate::params::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 使う側が知らせる、いまの状態
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signals {
    pub transport: OsdTransport,
    pub recording: bool,
    /// トラッキングを自動で合わせている
    pub tracking: bool,
    /// 映像の中の位置 [秒]。None なら、始めてからの時間
    pub position: Option<f64>,
    pub duration: Option<f64>,
    /// 音声の左右のピーク (0..1)
    pub audio: Option<[f32; 2]>,
    /// いまの時刻 [1970 年からの秒。その土地の時刻]
    pub now: Option<i64>,
}

/// 手動・スクリプトでの指示
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// 条件によらず出す。もう出しているなら何もしない
    Show,
    /// 初めから出し直す
    Restart,
    /// 条件によらず消す
    Hide,
    /// 条件に任せる
    Auto,
}

/// 出しているページ 1 つ
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageView {
    /// `OsdParams::pages` の番号
    pub page: usize,
    /// 出かかり具合 (0..1)
    pub amount: f32,
    pub leaving: bool,
    /// 出始めてからの時間 [秒]
    pub age: f64,
}

/// 1 回の更新で出すもの
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playout {
    /// 進行役の時計 [秒]
    pub time: f64,
    pub pages: Vec<PageView>,
    /// `{var:名前}` の値
    pub vars: Arc<BTreeMap<String, String>>,
    pub now: Option<i64>,
}

impl Playout {
    /// `other` から見た目が変わりうるか (流れている要素は、ここでは調べない)
    fn differs(&self, other: &Self) -> bool {
        let look = |p: &Self| p.pages.iter().map(|v| (v.page, v.amount.to_bits())).collect::<Vec<_>>();
        self.vars != other.vars || self.now != other.now || look(self) != look(other)
    }
}

/// ページごとの進み具合
#[derive(Clone, Debug)]
struct Run {
    id: String,
    /// None = 条件に任せる
    forced: Option<bool>,
    /// `forced` を決めたのがスクリプト
    scripted: bool,
    on: bool,
    /// 条件が揃った時刻
    since: f64,
    /// 出始めた時刻
    appeared: f64,
    amount: f32,
    /// 出そうとしている
    active: bool,
}

impl Run {
    fn new(id: &str) -> Self {
        Self { id: id.into(), forced: None, scripted: false, on: false, since: 0.0, appeared: 0.0, amount: 0.0, active: false }
    }

    fn cue(&mut self, cue: Cue, scripted: bool) {
        self.scripted = scripted;
        self.forced = match cue {
            Cue::Show | Cue::Restart => Some(true),
            Cue::Hide => Some(false),
            Cue::Auto => None,
        };
        if cue == Cue::Restart {
            // 条件が揃っていなかったことにする
            (self.on, self.amount) = (false, 0.0);
        }
    }
}

/// 編集画面へ渡す状態
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Status {
    /// 出しているページの id
    pub shown: Vec<String>,
    pub script_error: Option<String>,
    /// スクリプトの `print` の、新しいほうから数十行
    pub log: Vec<String>,
}

pub type SharedDirector = Arc<Mutex<Director>>;

#[derive(Default)]
pub struct Director {
    /// [`Director::follow`] で進めるときの合図
    pub signals: Signals,
    /// 使う側が [`Director::drive`] で進めている
    driven: bool,
    time: f64,
    runs: Vec<Run>,
    transport: Option<OsdTransport>,
    /// 今の動作になった時刻
    entered: f64,
    playout: Arc<Playout>,
    /// 編集中のページだけを出す (None = しない、Some(None) = ページを出さない)
    preview: Option<Option<String>>,
    preview_from: f64,
    #[cfg(feature = "script")]
    script: crate::script::Script,
}

impl Director {
    /// 次の更新まで `dt` 秒進める。以後は [`Director::follow`] では進まない。戻り値は、見た目が変わりうるか
    pub fn drive(&mut self, p: &OsdParams, signals: Signals, dt: f64) -> bool {
        self.driven = true;
        self.signals = signals;
        self.step(p, dt)
    }

    /// 描く側が 1 回描くたびに呼ぶ。使う側が進めていなければ `dt` 秒進める
    pub fn follow(&mut self, p: &OsdParams, dt: f64) -> Arc<Playout> {
        if !self.driven {
            self.step(p, dt);
        }
        self.playout.clone()
    }

    pub fn playout(&self) -> Arc<Playout> {
        self.playout.clone()
    }

    /// 手動の操作。その id のページがなければ false
    pub fn cue(&mut self, id: &str, cue: Cue) -> bool {
        let run = self.runs.iter_mut().find(|r| r.id == id);
        run.map(|r| r.cue(cue, false)).is_some()
    }

    /// 編集のため、条件によらず `page` だけを出す。None で元の動作に戻す
    pub fn set_preview(&mut self, preview: Option<Option<String>>) {
        if self.preview != preview {
            (self.preview, self.preview_from) = (preview, self.time);
        }
    }

    pub fn status(&self, p: &OsdParams) -> Status {
        let shown = self.playout.pages.iter().filter(|v| !v.leaving).filter_map(|v| p.pages.get(v.page)).map(|p| p.id.clone());
        Status {
            shown: shown.collect(),
            #[cfg(feature = "script")]
            script_error: self.script.error.clone(),
            #[cfg(feature = "script")]
            log: self.script.log.iter().cloned().collect(),
            ..Default::default()
        }
    }

    fn step(&mut self, p: &OsdParams, dt: f64) -> bool {
        self.time += if dt.is_finite() { dt.clamp(0.0, 1.0) } else { 0.0 };
        self.match_runs(p);
        let changed = self.transport.replace(self.signals.transport) != Some(self.signals.transport);
        if changed {
            self.entered = self.time;
        }
        let (tape, battery) = p.sim.left(self.time);
        #[cfg(feature = "script")]
        self.run_script(p, changed, tape, battery);

        let s = self.signals;
        let position = s.position.unwrap_or(self.time);
        let met = |w: &OsdWhen| {
            !w.manual
                && (w.transport.is_empty() || w.transport.contains(&s.transport))
                && w.recording.is_none_or(|r| r == s.recording)
                && (!w.tracking || s.tracking)
                && (!w.tape_low || tape <= p.sim.tape_low)
                && (!w.battery_low || battery * 100.0 <= p.sim.battery_low)
                && w.from.is_none_or(|t| position >= t)
                && w.to.is_none_or(|t| position < t)
        };
        let seconds = |v: f32| if v.is_finite() { v.max(0.0) as f64 } else { 0.0 };
        let mut taken = Vec::new();
        for (page, run) in p.pages.iter().zip(&mut self.runs) {
            let on = page.enabled && run.forced.unwrap_or_else(|| met(&page.when));
            // 時間で消えるページは、動作が変わるたびに出し直す
            let again = changed && page.hold > 0.0 && !page.when.transport.is_empty();
            if on && (!run.on || again) {
                run.since = self.time;
            }
            run.on = on;
            let age = self.time - run.since;
            let (delay, hold) = (seconds(page.delay), seconds(page.hold));
            let mut active = on && age >= delay && (hold == 0.0 || age < delay + hold);
            if active && page.group != 0 {
                active = !taken.contains(&page.group);
                taken.push(page.group);
            }
            if active && run.amount <= 0.0 {
                run.appeared = self.time;
            }
            run.active = active;
            let t = seconds(if active { page.enter } else { page.leave }.length());
            let by = if t > 0.0 { (dt / t) as f32 } else { 1.0 };
            run.amount = (if active { run.amount + by } else { run.amount - by }).clamp(0.0, 1.0);
        }
        let mut pages: Vec<_> = (self.runs.iter().enumerate())
            .filter(|(_, r)| r.amount > 0.0)
            .map(|(page, r)| PageView { page, amount: r.amount, leaving: !r.active, age: self.time - r.appeared })
            .collect();
        if let Some(id) = &self.preview {
            pages.clear();
            let page = id.as_ref().and_then(|id| p.pages.iter().position(|p| p.id == *id));
            pages.extend(page.map(|page| PageView { page, amount: 1.0, leaving: false, age: self.time - self.preview_from }));
        }
        let vars = self.vars();
        let now = s.now.filter(|_| p.clock == OsdClock::Wall);
        let next = Playout { time: self.time, pages, vars, now };
        let scrolls = |e: &OsdElement| e.enabled && e.scroll != OsdScroll::None;
        let moving = p.elements.iter().any(scrolls)
            || next.pages.iter().any(|v| p.pages[v.page].elements.iter().any(scrolls));
        let differs = moving || next.differs(&self.playout);
        self.playout = Arc::new(next);
        differs
    }

    /// 設定のページと `runs` の並びを揃える。残っているページの進み具合は保つ
    fn match_runs(&mut self, p: &OsdParams) {
        if self.runs.len() == p.pages.len() && self.runs.iter().zip(&p.pages).all(|(r, p)| r.id == p.id) {
            return;
        }
        let mut old = std::mem::take(&mut self.runs);
        let mut take = |id: &str| old.iter().position(|r| r.id == id).map(|i| old.swap_remove(i));
        self.runs = p.pages.iter().map(|p| take(&p.id).unwrap_or_else(|| Run::new(&p.id))).collect();
    }

    #[cfg(not(feature = "script"))]
    fn vars(&self) -> Arc<BTreeMap<String, String>> {
        Default::default()
    }

    #[cfg(feature = "script")]
    fn vars(&self) -> Arc<BTreeMap<String, String>> {
        self.script.vars.clone()
    }

    #[cfg(feature = "script")]
    fn run_script(&mut self, p: &OsdParams, changed: bool, tape: f32, battery: f32) {
        let fresh = self.script.load(&p.script);
        if fresh {
            self.release_scripted();
        }
        let input = crate::script::Input {
            signals: self.signals,
            time: self.time,
            since: self.time - self.entered,
            changed: changed || fresh,
            tape,
            battery,
            pages: self.runs.iter().map(|r| r.id.clone()).collect(),
        };
        let failed = self.script.error.is_some();
        for (id, cue) in self.script.update(input) {
            if let Some(r) = self.runs.iter_mut().find(|r| r.id == id) {
                r.cue(cue, true);
            }
        }
        if !failed && self.script.error.is_some() {
            // 止まったスクリプトの指示を残さない
            self.release_scripted();
        }
    }

    #[cfg(feature = "script")]
    fn release_scripted(&mut self) {
        self.runs.iter_mut().filter(|r| r.scripted).for_each(|r| r.cue(Cue::Auto, false));
    }
}

impl OsdTransition {
    fn length(self) -> f32 {
        if self.kind == OsdTransitionKind::Cut { 0.0 } else { self.seconds }
    }
}

#[cfg(test)]
#[path = "director_tests.rs"]
mod tests;
