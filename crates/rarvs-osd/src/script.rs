//! ページを切り替える Lua 5.4 のスクリプト。
//!
//! `update(s)` という関数を書いておくと、更新 (1 フィールド) のたびに呼ばれる。
//!
//! ```lua
//! function update(s)
//!   if s.transport == "review" then show("rewind") else auto("rewind") end
//!   set("speed", s.recording and "REC" or "")   -- {var:speed} で文字に差し込む
//! end
//! ```
//!
//! `s` の中身:
//! - `transport` ("loading" / "play" / "cue" / "review" / "still" / "stop")、`changed` (動作が変わった直後)、`since` (変わってからの秒数)
//! - `recording`、`tracking`、`position` と `duration` (映像の中の位置と長さ [秒]。長さは、ないことがある)
//! - `time` (始めてからの秒数)、`audio_left` と `audio_right` (0..1)、`tape` (残り [分])、`battery` (残り [%])
//! - `hour` `min` `sec` (いまの時刻。使う側が渡したときだけ)
//!
//! 使える関数: `show(id)` `hide(id)` `auto(id)` (条件に任せる) `restart(id)` (初めから出し直す)
//! `set(名前, 値)` `print(...)`。指示は、次に変えるまで続く。
//!
//! 設定ファイルに入って人に渡るものなので、ファイル・OS・ほかのコードの読み込みには触れないようにし、
//! 1 回の命令数とメモリに上限を付ける。

use crate::director::{Cue, Signals};
use mlua::{Error, Function, HookTriggers, Lua, LuaOptions, StdLib, Value, Variadic, VmState};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// 1 回の更新で実行できる命令の数
const LIMIT: u32 = 200_000;
/// 命令の数を調べる間隔
const STRIDE: u32 = 1000;
const MEMORY: usize = 16 << 20;
const LOG_LINES: usize = 50;
const MAX_VARS: usize = 256;
const MAX_TEXT: usize = 4096;

pub(crate) struct Input {
    pub signals: Signals,
    pub time: f64,
    pub since: f64,
    pub changed: bool,
    pub tape: f32,
    pub battery: f32,
    pub pages: Vec<String>,
}

/// スクリプトの関数が溜める指示
#[derive(Default)]
struct Orders {
    pages: Vec<String>,
    cues: Vec<(String, Cue)>,
    vars: BTreeMap<String, String>,
    log: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Script {
    source: String,
    vm: Option<Vm>,
    pub error: Option<String>,
    pub vars: Arc<BTreeMap<String, String>>,
    pub log: VecDeque<String>,
}

struct Vm {
    lua: Lua,
    orders: Arc<Mutex<Orders>>,
    spent: Arc<AtomicU32>,
    /// 本文をまだ実行していない
    fresh: bool,
}

/// 呼び出し元の一覧を除いた、エラーの 1 行目
fn brief(e: Error) -> String {
    let text = match &e {
        Error::CallbackError { cause, .. } => cause.to_string(),
        e => e.to_string(),
    };
    let line = text.lines().next().unwrap_or_default();
    ["runtime error: ", "syntax error: "].iter().fold(line, |l, p| l.strip_prefix(p).unwrap_or(l)).to_string()
}

fn cut(mut s: String) -> String {
    if s.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(0);
        s.truncate(end);
    }
    s
}

impl Vm {
    fn new() -> mlua::Result<Self> {
        let lua = Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8, LuaOptions::default())?;
        lua.set_memory_limit(MEMORY)?;
        let spent = Arc::new(AtomicU32::new(0));
        let count = spent.clone();
        lua.set_hook(HookTriggers::new().every_nth_instruction(STRIDE), move |_, _| {
            if count.fetch_add(STRIDE, Ordering::Relaxed) >= LIMIT {
                return Err(Error::runtime("the script took too long"));
            }
            Ok(VmState::Continue)
        })?;
        let g = lua.globals();
        // ほかのコードの読み込みと、打ち切りのエラーを握りつぶせるもの
        for name in ["load", "loadfile", "dofile", "pcall", "xpcall", "collectgarbage"] {
            g.set(name, Value::Nil)?;
        }
        let orders = Arc::new(Mutex::new(Orders::default()));
        for (name, cue) in [("show", Cue::Show), ("restart", Cue::Restart), ("hide", Cue::Hide), ("auto", Cue::Auto)] {
            let o = orders.clone();
            let f = lua.create_function(move |_, id: String| {
                let mut o = o.lock().unwrap();
                if !o.pages.contains(&id) {
                    return Err(Error::runtime(format!("no page \"{}\"", cut(id))));
                }
                o.cues.push((id, cue));
                Ok(())
            })?;
            g.set(name, f)?;
        }
        let text = |lua: &Lua, v: Value| -> mlua::Result<String> {
            let f: Function = lua.globals().get("tostring")?;
            Ok(cut(f.call::<mlua::String>(v)?.to_string_lossy()))
        };
        let o = orders.clone();
        g.set(
            "set",
            lua.create_function(move |lua, (name, value): (String, Value)| {
                let value = if value.is_nil() { None } else { Some(text(lua, value)?) };
                let vars = &mut o.lock().unwrap().vars;
                match value {
                    Some(v) if vars.len() < MAX_VARS || vars.contains_key(&name) => drop(vars.insert(name, v)),
                    Some(_) => return Err(Error::runtime("too many values")),
                    None => drop(vars.remove(&name)),
                }
                Ok(())
            })?,
        )?;
        let o = orders.clone();
        g.set(
            "print",
            lua.create_function(move |lua, args: Variadic<Value>| {
                let words = args.into_iter().map(|v| text(lua, v)).collect::<mlua::Result<Vec<_>>>()?;
                let log = &mut o.lock().unwrap().log;
                if log.len() < LOG_LINES {
                    log.push(cut(words.join(" ")));
                }
                Ok(())
            })?,
        )?;
        Ok(Self { lua, orders, spent, fresh: true })
    }

    fn update(&mut self, source: &str, input: &Input) -> mlua::Result<()> {
        self.spent.store(0, Ordering::Relaxed);
        if std::mem::take(&mut self.fresh) {
            self.lua.load(source).set_name("=script").set_mode(mlua::ChunkMode::Text).exec()?;
        }
        let Some(f) = self.lua.globals().get::<Option<Function>>("update")? else { return Ok(()) };
        let s = self.lua.create_table()?;
        let g = &input.signals;
        s.set("transport", g.transport.name())?;
        s.set("changed", input.changed)?;
        s.set("since", input.since)?;
        s.set("recording", g.recording)?;
        s.set("tracking", g.tracking)?;
        s.set("time", input.time)?;
        s.set("position", g.position.unwrap_or(input.time))?;
        s.set("duration", g.duration)?;
        let [left, right] = g.audio.unwrap_or_default();
        s.set("audio_left", left)?;
        s.set("audio_right", right)?;
        s.set("tape", input.tape)?;
        s.set("battery", input.battery * 100.0)?;
        if let Some(now) = g.now {
            let day = now.rem_euclid(86_400);
            s.set("hour", day / 3600)?;
            s.set("min", day / 60 % 60)?;
            s.set("sec", day % 60)?;
        }
        f.call(s)
    }
}

impl Script {
    /// スクリプトを差し替える。変わっていれば true
    pub fn load(&mut self, source: &str) -> bool {
        if self.source == source {
            return false;
        }
        *self = Self { source: source.into(), ..Self::default() };
        if !source.trim().is_empty() {
            match Vm::new() {
                Ok(vm) => self.vm = Some(vm),
                Err(e) => self.error = Some(brief(e)),
            }
        }
        true
    }

    /// 1 回分を実行し、出された指示を返す。エラーが出たら、書き直されるまで止める
    pub fn update(&mut self, mut input: Input) -> Vec<(String, Cue)> {
        let Some(vm) = &mut self.vm else { return Vec::new() };
        vm.orders.lock().unwrap().pages = std::mem::take(&mut input.pages);
        let result = vm.update(&self.source, &input);
        let mut orders = vm.orders.lock().unwrap();
        self.log.extend(orders.log.drain(..));
        let extra = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..extra);
        let cues = std::mem::take(&mut orders.cues);
        if *self.vars != orders.vars {
            self.vars = Arc::new(orders.vars.clone());
        }
        drop(orders);
        if let Err(e) = result {
            self.error = Some(brief(e));
            self.vm = None;
            self.vars = Default::default();
            return Vec::new();
        }
        cues
    }
}
