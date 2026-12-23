//! reVHS のデッキ本体。
//!
//! 1 秒に 59.94 回、デッキとテレビを 1 フィールド進め、RARVS のコアを通した映像と音を画面へ送る。
//! 部屋・カメラ・手の動きは画面側 (`revhs/web`) が持ち、機構の状態はすべてこちらが決める。

mod deck;
mod library;
mod media;
mod programs;
mod server;
mod sound;
mod tv;

use deck::{Button, Deck};
use library::Library;
use media::{FIELD_RATE, SAMPLE_RATE};
use serde::Deserialize;
use server::{Client, Connection};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tungstenite::Message;
use tv::{Tv, TvButton};

const PORT: u16 = 7390;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    Deck { button: Button },
    Tv { button: TvButton },
    Insert { id: String },
    Take,
    Label { id: String, text: String },
    #[serde(skip)]
    Connect(Connection),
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

struct Engine {
    library: Arc<Mutex<Library>>,
    deck: Deck,
    tv: Tv,
    clients: Vec<Client>,
    samples: SampleClock,
    levels: [f32; 2],
    fields: u64,
    /// 最後に送った状態
    sent: String,
    busy: Duration,
}

impl Engine {
    fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Deck { button } => self.deck.press(button),
            Cmd::Tv { button } => self.tv.press(button),
            Cmd::Insert { id } => self.deck.insert(&id),
            Cmd::Take => {
                let id = self.deck.status().tape;
                self.deck.take();
                // 抜いたテープの巻き位置を、棚の表示に反映する
                if let Some(card) = id.and_then(|id| self.library.lock().unwrap().card(&id)) {
                    self.broadcast(server::json(&serde_json::json!({ "t": "card", "card": card })));
                }
            }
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
            Cmd::Connect(Connection(c)) => {
                // 途中からつないだ画面にも、入っているテープのラベルが描けるように
                if let Some(card) = self.deck.status().tape.and_then(|id| self.library.lock().unwrap().card(&id)) {
                    let _ = c.tx.try_send(server::json(&serde_json::json!({ "t": "card", "card": card })));
                }
                self.clients.push(c);
                self.sent.clear();
            }
        }
    }

    fn broadcast(&self, m: Message) {
        for c in &self.clients {
            let _ = c.tx.try_send(m.clone());
        }
    }

    fn field(&mut self) {
        self.fields += 1;
        let watching = self.tv.status.power && self.tv.status.video;
        if watching {
            self.deck.align();
        }
        self.deck.step();
        self.tv.step();

        let n = self.samples.next();
        let mut tape = vec![0.0f32; n * 2];
        let mut mechanism = vec![0.0f32; n];
        self.deck.tape_audio(&mut tape);
        self.deck.mechanism_audio(&mut mechanism);
        for (l, c) in self.levels.iter_mut().zip([0, 1]) {
            let peak = tape.iter().skip(c).step_by(2).fold(0.0f32, |m, v| m.max(v.abs()));
            *l = peak.max(*l * 0.90);
        }

        let picture = if watching {
            let field = self.deck.pipeline.field_index();
            Some(server::video(self.deck.picture(), field))
        } else {
            // テレビを消しているか、放送を見ている: テープの音はテレビから出ない
            tape.fill(0.0);
            self.tv.receive(&mut tape).map(|f| server::video(f, self.fields))
        };
        self.broadcast(server::audio(&tape, &mechanism, self.levels));
        if let Some(m) = picture {
            for c in &self.clients {
                if c.credit.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n > 0).then_some(n - 1)).is_ok() && c.tx.try_send(m.clone()).is_err() {
                    c.credit.fetch_add(1, Ordering::AcqRel);
                }
            }
        }
        if let Some(text) = self.deck.message.take() {
            self.broadcast(server::json(&serde_json::json!({ "t": "message", "text": text })));
        }
        if self.fields.is_multiple_of(2) {
            let state = serde_json::json!({ "t": "state", "deck": self.deck.status(), "tv": self.tv.status, "tv_osd": self.tv.osd() });
            let text = state.to_string();
            if text != self.sent {
                self.broadcast(Message::Text(text.clone().into()));
                self.sent = text;
            }
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let period = Duration::from_secs_f64(1.0 / FIELD_RATE);
        let mut due = Instant::now();
        loop {
            // 誰も見ていないあいだは、テープも止めておく
            if self.clients.is_empty() {
                self.deck.remember();
                self.library.lock().unwrap().save();
                match rx.recv() {
                    Ok(c) => self.command(c),
                    Err(_) => return,
                }
                due = Instant::now();
            }
            while let Ok(c) = rx.try_recv() {
                self.command(c);
            }
            self.clients.retain(|c| !c.closed.load(Ordering::Acquire));
            let start = Instant::now();
            self.field();
            self.busy += start.elapsed();
            if self.fields.is_multiple_of(600) {
                if std::env::var_os("REVHS_STATS").is_some() {
                    eprintln!("1 フィールド {:.1} ms", self.busy.as_secs_f64() * 1e3 / 600.0);
                }
                self.busy = Duration::ZERO;
                self.library.lock().unwrap().save();
            }
            due += period;
            match due.checked_duration_since(Instant::now()) {
                Some(d) => std::thread::sleep(d),
                // 大きく遅れたら、取り戻そうとせずに仕切り直す
                None if due.elapsed() > Duration::from_millis(100) => due = Instant::now(),
                None => {}
            }
        }
    }
}

/// 画面のファイル: 環境変数 `REVHS_WEB` → 実行ファイルの隣の `web` → リポジトリのビルド結果
fn web_root() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("web")));
    std::env::var_os("REVHS_WEB")
        .map(PathBuf::from)
        .or(beside.filter(|p| p.is_dir()))
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web/dist")))
}

fn main() {
    let mut port = PORT;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => match args.next().and_then(|p| p.parse().ok()) {
                Some(p) => port = p,
                None => return eprintln!("--port には番号を指定してください"),
            },
            _ => return println!("使い方: revhs [--port {PORT}]"),
        }
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ポート {port} で待てません: {e}");
            std::process::exit(1);
        }
    };
    println!("reVHS - Built on the RARVS Project");
    println!("ブラウザで http://127.0.0.1:{port}/ を開いてください (終わるには Ctrl+C)");
    let library = Arc::new(Mutex::new(Library::open()));
    let (tx, rx) = mpsc::channel();
    let shelf = library.clone();
    std::thread::spawn(move || server::serve(listener, web_root(), shelf, tx));
    let engine = Engine {
        deck: Deck::new(library.clone()),
        library,
        tv: Tv::new(),
        clients: Vec::new(),
        samples: SampleClock::default(),
        levels: [0.0; 2],
        fields: 0,
        sent: String::new(),
        busy: Duration::ZERO,
    };
    engine.run(rx);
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
