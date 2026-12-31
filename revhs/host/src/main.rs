//! reVHS のデッキ本体。
//!
//! 1 秒に 59.94 回、デッキとテレビを 1 フィールド進め、RARVS のコアを通した映像と音を画面へ送る。
//! 部屋は自前のウィンドウ ([`window`]) に映す。`--serve` を付けると、ウィンドウを出さずにブラウザを待つ。
//! 部屋・カメラ・手の動きは画面側 (`revhs/web`) が持ち、機構の状態はすべてこちらが決める。

// 配るビルドでは、ウィンドウの後ろにコンソールを出さない
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod deck;
mod feed;
mod fetch;
mod library;
mod media;
mod osd;
mod output;
mod programs;
mod record;
mod server;
mod sound;
mod stream;
mod tv;
mod wall;
mod window;
mod words;

use deck::{Button, Deck, Source};
use fetch::Parcel;
use library::Library;
use media::{FIELD_RATE, SAMPLE_RATE};
use output::Outputs;
use serde::Deserialize;
use server::{Client, Connection};
use stream::Stream;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tungstenite::Message;
use tv::{Cable, Tv, TvButton, TvKind};
use wall::{Wall, WallButton};
use words::say;

const PORT: u16 = 7390;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    Deck { button: Button },
    Tv { button: TvButton },
    /// テレビを取り替える
    Swap { to: TvKind },
    /// デッキとテレビの画面表示を、漢字で書くか、半角カナで書くか
    Osd { kanji: bool },
    Insert { id: String },
    Take,
    Cable { to: Option<Cable> },
    /// 壁の箱のボタン
    Wall { button: WallButton },
    /// 壁の箱の線を、デッキの裏にさす・抜く
    Wire { on: bool },
    Label { id: String, text: String },
    /// 段ボール箱のラベルに書かれた URL の動画を取り寄せる
    Fetch { url: String },
    /// 取り寄せをやめる、箱から出たテープや紙を受け取る
    Unbox,
    /// 手に持っているテープ
    Hold { id: Option<String> },
    /// 配信モードの切り替えと設定
    Stream { to: Stream },
    /// 配信モードで、棚のテープをすぐに映す
    Show { id: String },
    /// 配信モードで、一覧の外部入力をすぐに映す
    Pick { at: usize, name: String },
    /// 配信モードで、テレビに出す映像を選ぶ
    Source { to: Source },
    /// 配信モードの画面で変えた、デッキの画質
    Picture { to: osd::Settings },
    /// 配信モードの画面で変えた、テレビの音量や明るさ
    Screen { to: tv::Panel },
    /// 画面で選んだ画質。`light` なら、テープの信号を軽い近似で計算する
    Quality { light: bool },
    /// 設定と、テープごとに覚えたことを、すべてはじめの状態に戻す
    Reset,
    /// ウィンドウに落とされた動画ファイル
    #[serde(skip)]
    Drop(PathBuf),
    #[serde(skip)]
    Connect(Connection),
    /// 巻き位置を書き留めて終わる
    #[serde(skip)]
    Quit,
}

/// 1 フィールドぶんのサンプル数 (800.8) を、端数を持ち越しながら割り当てる
#[derive(Default)]
struct SampleClock {
    owed: f64,
}

impl SampleClock {
    fn next(&mut self) -> usize {
        self.owed += SAMPLE_RATE / FIELD_RATE;
        let n = self.owed.floor();
        self.owed -= n;
        n as usize
    }
}

/// デバッグ表示に送る、[`METER_FIELDS`] フィールドぶんの処理時間
struct Meter {
    since: Instant,
    fields: u32,
    /// 機構・音・映像・送信に掛かった時間
    parts: [Duration; 4],
    worst: Duration,
    /// 1 フィールドの持ち時間を超えた回数
    over: u32,
    /// 画面が前の映像を描き終えておらず、送らなかった枚数
    skipped: u32,
}

const METER_FIELDS: u32 = 30;

impl Meter {
    fn new() -> Self {
        Self { since: Instant::now(), fields: 0, parts: [Duration::ZERO; 4], worst: Duration::ZERO, over: 0, skipped: 0 }
    }

    /// 1 フィールドの区切りの時刻 (始まり、機構、音、映像、送信の終わり) を足す
    fn add(&mut self, marks: [Instant; 5]) {
        for (p, m) in self.parts.iter_mut().zip(marks.windows(2)) {
            *p += m[1] - m[0];
        }
        let all = marks[4] - marks[0];
        self.worst = self.worst.max(all);
        self.over += (all.as_secs_f64() * FIELD_RATE > 1.0) as u32;
        self.fields += 1;
    }

    fn report(&self) -> serde_json::Value {
        let n = self.fields.max(1) as f64;
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let [step, sound, picture, send] = self.parts.map(|d| ms(d) / n);
        serde_json::json!({
            "rate": n / self.since.elapsed().as_secs_f64(),
            "step": step, "sound": sound, "picture": picture, "send": send,
            "worst": ms(self.worst), "over": self.over, "skipped": self.skipped,
        })
    }
}

struct Engine {
    library: Arc<Mutex<Library>>,
    deck: Deck,
    tv: Tv,
    parcel: Parcel,
    wall: Wall,
    stream: Stream,
    outputs: Arc<Outputs>,
    held: Option<String>,
    clients: Vec<Client>,
    samples: SampleClock,
    levels: [f32; 2],
    fields: u64,
    /// 最後に送った状態
    sent: String,
    busy: Duration,
    meter: Meter,
    /// 遅れを取り戻せずに仕切り直した回数
    resets: u32,
}

impl Engine {
    /// 配信モードで、選んだ映像がテレビに出るところまでつなぐ
    fn air(&mut self, source: Source) {
        self.tv.watch_video();
        if let Some(c) = self.tv.status.cable {
            self.deck.connect(c.connection());
        }
        self.deck.select(source);
        if source == Source::Line {
            self.wall.plug(true);
        }
    }

    fn set_stream(&mut self, to: Stream) {
        let entering = to.on && !self.stream.on;
        self.stream = to;
        self.deck.set_stream(to);
        self.wall.patient = to.on;
        self.outputs.set(to.on && to.ndi, to.on && to.spout);
        if entering {
            self.tv.status.menu = false;
            self.air(self.deck.status().source);
        }
    }

    fn command(&mut self, c: Cmd) {
        match c {
            // 矢印と OK と BACK は、テレビのメニューが出ていれば、そちらに効く
            Cmd::Deck { button } => match button.key().filter(|_| self.tv.status.menu) {
                Some(key) => {
                    let before = self.tv.settings();
                    self.tv.navigate(key);
                    self.deck.face(self.tv.settings());
                    if self.tv.settings() != before {
                        self.library.lock().unwrap().set_tv_settings(self.tv.settings());
                    }
                }
                None => self.deck.press(button),
            },
            Cmd::Tv { button } => self.tv.press(button),
            Cmd::Swap { to } => {
                self.tv.swap(to);
                self.deck.face(self.tv.settings());
                self.library.lock().unwrap().set_tv_settings(self.tv.settings());
            }
            Cmd::Osd { kanji } => {
                words::set_kanji(kanji);
                self.tv.reword();
            }
            Cmd::Insert { id } => self.deck.insert(&id),
            Cmd::Take => {
                let id = self.deck.status().tape;
                self.deck.take();
                // 抜いたテープの巻き位置を、棚の表示に反映する
                if let Some(card) = id.and_then(|id| self.library.lock().unwrap().card(&id)) {
                    self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
                }
            }
            Cmd::Cable { to } => {
                self.tv.plug(to);
                if let Some(c) = to {
                    self.deck.connect(c.connection());
                }
            }
            Cmd::Wall { button } => self.wall.press(button),
            Cmd::Wire { on } => self.wall.plug(on),
            Cmd::Label { id, text } => {
                let text: String = text.chars().filter(|c| !c.is_control()).take(60).collect();
                let card = {
                    let mut l = self.library.lock().unwrap();
                    if l.card(&id).is_none() {
                        return;
                    }
                    l.update(&id, |m| m.label = (!text.trim().is_empty()).then_some(text));
                    l.card(&id)
                };
                self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
            }
            Cmd::Fetch { url } => self.parcel.order(&url, &self.library),
            Cmd::Unbox => self.parcel.clear(),
            Cmd::Hold { id } => self.held = id,
            Cmd::Stream { to } => {
                let to = to.clamped();
                self.set_stream(to);
                self.library.lock().unwrap().set_stream(to);
            }
            Cmd::Show { id } => {
                self.air(self.deck.status().source);
                self.deck.swap(&id);
            }
            Cmd::Pick { at, name } => {
                if self.wall.pick(at, &name) {
                    self.air(Source::Line);
                }
            }
            Cmd::Source { to } => self.air(to),
            Cmd::Picture { to } => self.deck.adjust(to),
            Cmd::Screen { to } => {
                self.tv.adjust(to);
                self.deck.face(self.tv.settings());
                self.library.lock().unwrap().set_tv_settings(self.tv.settings());
            }
            Cmd::Quality { light } => self.deck.set_light(light),
            Cmd::Reset => {
                // 入っているテープは、巻き位置を書き留めずに棚へ戻す
                self.library.lock().unwrap().reset();
                self.deck = Deck::new(self.library.clone());
                self.tv = Tv::new(self.library.lock().unwrap().tv_settings());
                self.deck.face(self.tv.settings());
                self.wall = Wall::new();
                self.stream = Stream::default();
                self.outputs.set(false, false);
                // 画面は、これを受け取ると自分の設定も消して開き直す
                self.broadcast(server::json(&serde_json::json!({ "t": "reset" })));
            }
            Cmd::Drop(path) => {
                let card = self.library.lock().unwrap().adopt(&path);
                match card {
                    Some(card) => {
                        self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
                        self.deck.swap(&card.id);
                    }
                    None => self.deck.message = Some(say("動画ファイルではありません", "This is not a video file").to_owned()),
                }
            }
            Cmd::Connect(Connection(c)) => {
                // 途中からつないだ画面にも、入っているテープと箱から出たテープのラベルが描けるように
                for id in [self.deck.status().tape, self.parcel.tape()].into_iter().flatten() {
                    let Some(card) = self.library.lock().unwrap().card(&id) else { continue };
                    let _ = c.tx.try_send(server::json(&serde_json::json!({ "t": "card", "card": card })));
                }
                // 配信モードのまま閉じていたら、つないだところでテレビを点ける
                if self.clients.is_empty() && self.stream.on {
                    self.air(self.deck.status().source);
                }
                self.clients.push(c);
                self.sent.clear();
            }
            // `run` が先に見て終わる
            Cmd::Quit => {}
        }
    }

    fn broadcast(&self, m: Message) {
        for c in &self.clients {
            let _ = c.tx.try_send(m.clone());
        }
    }

    fn field(&mut self) {
        let start = Instant::now();
        self.fields += 1;
        let watching = self.tv.status.power && self.tv.status.video;
        if watching {
            self.deck.align();
        }
        let n = self.samples.next();
        self.wall.step();
        let mut line = vec![0.0f32; n * 2];
        let frame = self.wall.send(&mut line);
        self.deck.feed(frame, &line);
        self.deck.step();
        self.tv.step();
        if let Some(id) = self.parcel.step() {
            let mut keep = self.deck.tapes();
            keep.extend(self.held.clone());
            keep.push(id.clone());
            let (card, gone) = {
                let mut l = self.library.lock().unwrap();
                (l.card(&id), l.expire(&library::youtube_dir(), library::YOUTUBE_LIMIT, &keep))
            };
            if let Some(card) = card {
                self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
            }
            if !gone.is_empty() {
                self.broadcast(server::json(&serde_json::json!({ "t": "gone", "ids": gone })));
            }
        }
        if let Some(id) = self.deck.edited.take() {
            let card = self.library.lock().unwrap().card(&id);
            self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
        }
        if std::mem::take(&mut self.deck.restocked) {
            self.broadcast(server::json(&serde_json::json!({ "t": "restock" })));
        }
        let stepped = Instant::now();

        let mut tape = vec![0.0f32; n * 2];
        let mut mechanism = vec![0.0f32; n];
        self.deck.tape_audio(&mut tape);
        self.deck.mechanism_audio(&mut mechanism);
        for (l, c) in self.levels.iter_mut().zip([0, 1]) {
            let peak = tape.iter().skip(c).step_by(2).fold(0.0f32, |m, v| m.max(v.abs()));
            *l = peak.max(*l * 0.90);
        }

        let heard = Instant::now();
        let picture = if watching {
            let (frame, field) = self.deck.picture(self.tv.signal());
            Some(server::video(frame, field))
        } else {
            // テレビを消しているか、放送を見ている: デッキの音はテレビから出ない
            tape.fill(0.0);
            self.tv.receive(&mut tape).map(|f| server::video(f, self.fields))
        };
        self.outputs.sound(&tape, self.tv.gain());
        let drawn = Instant::now();
        self.broadcast(server::audio(&tape, &mechanism, self.levels));
        if let Some(m) = picture {
            for c in &self.clients {
                if c.credit.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n > 0).then_some(n - 1)).is_err() {
                    self.meter.skipped += 1;
                } else if c.tx.try_send(m.clone()).is_err() {
                    c.credit.fetch_add(1, Ordering::AcqRel);
                }
            }
        }
        if let Some(text) = self.deck.message.take() {
            self.broadcast(server::json(&serde_json::json!({ "t": "message", "text": text })));
        }
        if self.fields.is_multiple_of(2) {
            let hidden = self.stream.on && !self.stream.osd && !self.tv.status.menu;
            let osd = self.tv.osd().filter(|_| !hidden);
            let state = serde_json::json!({ "t": "state", "deck": self.deck.status(), "tv": self.tv.status, "tv_osd": osd, "parcel": self.parcel.status(), "wall": self.wall.status(), "stream": self.stream, "outputs": self.outputs.status(), "picture": self.deck.settings() });
            let text = state.to_string();
            if text != self.sent {
                self.broadcast(Message::Text(text.clone().into()));
                self.sent = text;
            }
        }
        self.meter.add([start, stepped, heard, drawn, Instant::now()]);
        if self.meter.fields >= METER_FIELDS {
            let stats = serde_json::json!({ "t": "stats", "host": self.meter.report(), "resets": self.resets, "deck": self.deck.probe() });
            self.broadcast(server::json(&stats));
            self.meter = Meter::new();
        }
    }

    /// 巻き位置と傷みを書き出す
    fn save(&mut self) {
        self.deck.remember();
        self.library.lock().unwrap().save();
    }

    /// 録画を止めて、動画にまとめ終わるのを待ってから、覚え書きを書き出す
    fn close(&mut self) {
        self.deck.halt();
        while !self.library.lock().unwrap().busy.is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.save();
        self.outputs.close();
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let period = Duration::from_secs_f64(1.0 / FIELD_RATE);
        let mut due = Instant::now();
        loop {
            // 誰も見ていないあいだは、テープも止めておく
            if self.clients.is_empty() {
                // カメラも放すので、録画もここまでにする
                self.deck.halt();
                self.save();
                self.wall.off();
                match rx.recv() {
                    Ok(Cmd::Quit) | Err(_) => return self.close(),
                    Ok(c) => self.command(c),
                }
                due = Instant::now();
                self.meter = Meter::new();
            }
            while let Ok(c) = rx.try_recv() {
                if matches!(c, Cmd::Quit) {
                    return self.close();
                }
                self.command(c);
            }
            self.clients.retain(|c| !c.closed.load(Ordering::Acquire));
            let start = Instant::now();
            self.field();
            self.busy += start.elapsed();
            if self.fields.is_multiple_of(600) {
                if std::env::var_os("REVHS_STATS").is_some() {
                    eprintln!("{} {:.1} ms", say("1 フィールド", "One field"), self.busy.as_secs_f64() * 1e3 / 600.0);
                }
                self.busy = Duration::ZERO;
                self.library.lock().unwrap().save();
            }
            due += period;
            match due.checked_duration_since(Instant::now()) {
                Some(d) => std::thread::sleep(d),
                // 大きく遅れたら、取り戻そうとせずに仕切り直す
                None if due.elapsed() > Duration::from_millis(100) => {
                    self.resets += 1;
                    due = Instant::now();
                }
                None => {}
            }
        }
    }
}

/// 画面のファイルを読むフォルダ: 環境変数 `REVHS_WEB` → 実行ファイルの隣の `web`。どちらもなければ埋め込んだものを使う
fn web_root() -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("web")));
    std::env::var_os("REVHS_WEB").map(PathBuf::from).or(beside.filter(|p| p.is_dir()))
}

/// コンソールから起動されたときは、そこに文字を出せるようにする
fn attach_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process: u32) -> i32;
        }
        const PARENT: u32 = u32::MAX;
        // SAFETY: ポインタを渡さない。親にコンソールがなければ失敗するだけ
        unsafe { AttachConsole(PARENT) };
    }
}

/// ダイアログを出し、押されたボタンの番号を返す
#[cfg(windows)]
fn message(text: &str, kind: u32) -> i32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(owner: *const u8, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("reVHS"));
    // SAFETY: どちらの文字列も 0 で終わり、呼び出しのあいだ生きている
    unsafe { MessageBoxW(std::ptr::null(), text.as_ptr(), title.as_ptr(), kind) }
}

/// WebView2 ランタイムがなく、導入プログラムが実行ファイルの隣にあれば、尋ねてから入れる。
/// 入らなかったときは、ウィンドウを開くところで理由を伝える
#[cfg(windows)]
fn prepare_webview() {
    const YES_NO_QUESTION: u32 = 0x4 | 0x20;
    const YES: i32 = 6;
    if wry::webview_version().is_ok() {
        return;
    }
    let setup = media::tool("MicrosoftEdgeWebview2Setup");
    if !setup.is_file() {
        return;
    }
    let ask = say(
        "画面を出すための Microsoft Edge WebView2 ランタイムが、この PC に入っていません。\nインターネットからダウンロードして入れますか?",
        "The Microsoft Edge WebView2 Runtime, which reVHS uses to show its window, is not installed on this PC.\nDownload and install it from the internet?",
    );
    if message(ask, YES_NO_QUESTION) == YES
        && let Err(e) = std::process::Command::new(setup).arg("/install").status()
    {
        eprintln!("WebView2: {e}");
    }
}

/// 始められない理由を伝えて終わる。`dialog` ならコンソールが見えないので、ダイアログでも出す
fn fail(text: &str, dialog: bool) -> ! {
    eprintln!("{text}");
    #[cfg(windows)]
    if dialog {
        const ICON_ERROR: u32 = 0x10;
        message(text, ICON_ERROR);
    }
    #[cfg(not(windows))]
    let _ = dialog;
    std::process::exit(1);
}

fn main() {
    attach_console();
    let (mut port, mut serve) = (PORT, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => match args.next().and_then(|p| p.parse().ok()) {
                Some(p) => port = p,
                None => return eprintln!("{}", say("--port には番号を指定してください", "--port needs a number")),
            },
            "--serve" => serve = true,
            _ => return println!("{}: revhs [--serve] [--port {PORT}]", say("使い方", "Usage")),
        }
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            let why = say(
                format!("ポート {port} が使われています。reVHS がもう動いていないか確かめてください。"),
                format!("Port {port} is in use. Check whether reVHS is already running."),
            );
            fail(&format!("{why}\n{e}"), !serve)
        },
    };
    // `--port 0` なら、空いている番号が決まる
    let port = listener.local_addr().map_or(port, |a| a.port());
    println!("reVHS - Built on the RARVS Project");
    #[cfg(windows)]
    if !serve {
        prepare_webview();
    }
    let library = Arc::new(Mutex::new(Library::open()));
    record::recover(&library);
    let (tx, rx) = mpsc::channel();
    let (shelf, commands) = (library.clone(), tx.clone());
    let outputs = Arc::new(Outputs::default());
    let pictures = outputs.clone();
    std::thread::spawn(move || server::serve(listener, web_root(), shelf, commands, pictures));
    // ウィンドウは主スレッドでしか動かせないので、デッキを別のスレッドで回す
    let engine = std::thread::spawn(move || {
        let tv = Tv::new(library.lock().unwrap().tv_settings());
        let mut deck = Deck::new(library.clone());
        deck.face(tv.settings());
        let stream = library.lock().unwrap().stream();
        let mut engine = Engine {
            deck,
            library,
            tv,
            parcel: Parcel::default(),
            wall: Wall::new(),
            stream: Stream::default(),
            outputs,
            held: None,
            clients: Vec::new(),
            samples: SampleClock::default(),
            levels: [0.0; 2],
            fields: 0,
            sent: String::new(),
            busy: Duration::ZERO,
            meter: Meter::new(),
            resets: 0,
        };
        engine.set_stream(stream);
        engine.run(rx);
    });
    if serve {
        #[cfg(windows)]
        rarvs_livein::use_real_pixels();
        let url = format!("http://127.0.0.1:{port}/");
        println!("{}", say(format!("ブラウザで {url} を開いてください (終わるには Ctrl+C)"), format!("Open {url} in a browser (Ctrl+C to quit)")));
        let _ = engine.join();
        return;
    }
    let drops = tx.clone();
    let drop = move |paths: Vec<PathBuf>| {
        if let Some(p) = library::pick_video(&paths) {
            let _ = drops.send(Cmd::Drop(p.clone()));
        }
    };
    let quit = move || {
        let _ = tx.send(Cmd::Quit);
        let _ = engine.join();
    };
    if let Err(e) = window::run(port, library::data_dir().join("webview"), drop, quit) {
        let why = say(
            "ウィンドウを開けません。revhs --serve で起動すると、ブラウザで使えます。",
            "Cannot open the window. Run revhs --serve to use it in a browser.",
        );
        fail(&format!("{why}\n{e}"), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_add_up() {
        let mut c = SampleClock::default();
        let n: usize = (0..240).map(|_| c.next()).sum();
        assert!((192_191..=192_192).contains(&n), "{n}");
    }
}
