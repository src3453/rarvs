//! 部屋 (ブラウザの Three.js) との通信。画面のファイルの配信と WebSocket を 1 つのポートで受ける。
//!
//! このサーバーはフォルダの中身を答えるので、自分の PC の、このページからの接続だけを受ける:
//! 127.0.0.1 でだけ待ち、`Host` と `Origin` が自分のものでなければ断る。

use crate::Cmd;
use crate::library::{Library, Shelf};
use crate::output::Outputs;
use crate::words::{self, say};
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use tungstenite::protocol::{Role, WebSocket};
use tungstenite::{Bytes, Message};

/// 送り待ちの上限。音は 1 秒に 60 個
const QUEUE: usize = 240;
/// 画面側が受け取り済みにするまでに送ってよい映像の枚数。
/// 往復は普段 1 フィールド弱で、混み合うと 2 フィールドを超える。画面が止まったときに溜まるのも、この枚数まで
pub const FRAME_CREDIT: i32 = 3;

pub struct Client {
    pub tx: mpsc::SyncSender<Message>,
    pub credit: Arc<AtomicI32>,
    pub closed: Arc<AtomicBool>,
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Request {
    /// 映像を 1 枚描いた
    Ack,
    Browse { path: String },
    #[serde(untagged)]
    Machine(Cmd),
}

/// 実行ファイルに埋め込んだ画面のファイル (`build.rs`)
mod web {
    include!(concat!(env!("OUT_DIR"), "/web.rs"));
}

struct Site {
    port: u16,
    /// 画面のファイルのフォルダ。None なら実行ファイルに埋め込んだもの
    root: Option<PathBuf>,
    library: Arc<Mutex<Library>>,
    engine: mpsc::Sender<Cmd>,
    outputs: Arc<Outputs>,
}

pub fn serve(listener: TcpListener, root: Option<PathBuf>, library: Arc<Mutex<Library>>, engine: mpsc::Sender<Cmd>, outputs: Arc<Outputs>) {
    let port = listener.local_addr().map_or(0, |a| a.port());
    let site = Arc::new(Site { port, root, library, engine, outputs });
    for stream in listener.incoming().flatten() {
        let site = site.clone();
        std::thread::spawn(move || site.handle(stream));
    }
}

struct Head {
    path: String,
    host: String,
    origin: Option<String>,
    websocket: bool,
}

/// 要求の先頭を、読み進めずに見る
fn peek(stream: &TcpStream) -> Option<(Head, usize)> {
    let mut buf = [0u8; 8192];
    for _ in 0..200 {
        let n = stream.peek(&mut buf).ok()?;
        if let Some(end) = buf[..n].windows(4).position(|w| w == b"\r\n\r\n") {
            let text = std::str::from_utf8(&buf[..end]).ok()?;
            let mut lines = text.split("\r\n");
            let mut first = lines.next()?.split(' ');
            if first.next()? != "GET" {
                return None;
            }
            let path = first.next()?.to_owned();
            let find = |name: &str| {
                text.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned())
            };
            let head = Head {
                path,
                host: find("host").unwrap_or_default(),
                origin: find("origin"),
                websocket: find("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")),
            };
            return Some((head, end + 4));
        }
        if n == 0 || n == buf.len() {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    None
}

/// `127.0.0.1` か `localhost` の、許したポートか
fn local(authority: &str, ports: &[u16]) -> bool {
    authority
        .rsplit_once(':')
        .is_some_and(|(h, p)| matches!(h, "127.0.0.1" | "localhost") && p.parse().is_ok_and(|p| ports.contains(&p)))
}

/// 開発用の Vite のポート
const DEV_PORT: u16 = 1430;

impl Site {
    fn handle(&self, mut stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
        let Some((head, len)) = peek(&stream) else { return };
        let ports = [self.port, DEV_PORT];
        let from_here = head.origin.as_deref().is_none_or(|o| o.strip_prefix("http://").is_some_and(|a| local(a, &ports)));
        if !local(&head.host, &ports) || !from_here {
            let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        if head.websocket {
            // ブラウザは必ず Origin を付ける
            if head.origin.is_some() {
                let _ = stream.set_read_timeout(None);
                if head.path == "/ws/out" {
                    return self.pictures(stream);
                }
                // 棚やテープの題を送る前に、ページの言語に合わせる
                words::follow(&head.path);
                self.websocket(stream);
            }
            return;
        }
        let mut skip = vec![0; len];
        if stream.read_exact(&mut skip).is_err() {
            return;
        }
        let path = head.path.split(['?', '#']).next().unwrap_or("/");
        let (status, kind, body) = match path.strip_prefix("/photo/") {
            Some(id) => match self.photo(id) {
                Some(jpeg) => ("200 OK", "image/jpeg", jpeg),
                None => ("404 Not Found", "text/plain", vec![]),
            },
            None => self.file(path),
        };
        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes()).and_then(|_| stream.write_all(&body));
    }

    fn photo(&self, id: &str) -> Option<Vec<u8>> {
        let (path, seconds) = {
            let l = self.library.lock().unwrap();
            (l.path(id)?, l.seconds(id))
        };
        crate::media::thumbnail(&path, seconds.unwrap_or(5.0))
    }

    fn file(&self, path: &str) -> (&'static str, &'static str, Vec<u8>) {
        let name = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
        let rel = Path::new(name);
        let inside = rel.components().all(|c| matches!(c, Component::Normal(_)));
        let kind = match rel.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("woff2") => "font/woff2",
            Some("ttf") => "font/ttf",
            Some("woff") => "font/woff",
            Some("svg") => "image/svg+xml",
            _ => "application/octet-stream",
        };
        let body = match &self.root {
            Some(root) if inside => std::fs::read(root.join(rel)).ok(),
            Some(_) => None,
            None => web::FILES.iter().find(|f| f.0 == name).map(|f| f.1.to_vec()),
        };
        match body {
            Some(b) => ("200 OK", kind, b),
            _ if path == "/" => (
                "200 OK",
                "text/html; charset=utf-8",
                say(
                    "<meta charset=utf-8><p>画面のファイルがありません。<code>revhs/web</code> で <code>npm install && npm run build</code> を実行してから、reVHS をビルドし直してください。",
                    "<meta charset=utf-8><p>The page files are missing. Run <code>npm install && npm run build</code> in <code>revhs/web</code>, then build reVHS again.",
                )
                .into(),
            ),
            _ => ("404 Not Found", "text/plain", vec![]),
        }
    }

    /// NDI と Spout2 で送る絵を、画面から受け取る
    fn pictures(&self, stream: TcpStream) {
        let Ok(mut ws) = tungstenite::accept(stream) else { return };
        if !self.outputs.claim() {
            let _ = ws.close(None);
            return;
        }
        // 受け入れたことを知らせる
        if ws.send(Message::Text("ok".into())).is_ok() {
            while let Ok(m) = ws.read() {
                if let Message::Binary(b) = m {
                    self.outputs.picture(&b);
                }
            }
        }
        self.outputs.release();
    }

    fn websocket(&self, stream: TcpStream) {
        let Ok(mut ws) = tungstenite::accept(stream) else { return };
        let Ok(out) = ws.get_ref().try_clone() else { return };
        let (tx, rx) = mpsc::sync_channel::<Message>(QUEUE);
        let credit = Arc::new(AtomicI32::new(FRAME_CREDIT));
        let closed = Arc::new(AtomicBool::new(false));
        let done = closed.clone();
        // 読む側と書く側を分ける (映像を書いているあいだも、ボタンをすぐ受ける)
        std::thread::spawn(move || {
            let mut ws = WebSocket::from_raw_socket(out, Role::Server, None);
            while let Ok(m) = rx.recv() {
                if ws.send(m).is_err() {
                    break;
                }
            }
            done.store(true, Ordering::Release);
            let _ = ws.get_ref().shutdown(std::net::Shutdown::Both);
        });
        let client = Client { tx: tx.clone(), credit: credit.clone(), closed: closed.clone() };
        if self.engine.send(Cmd::Connect(Connection(client))).is_err() {
            return;
        }
        let generation = Arc::new(AtomicI32::new(0));
        while let Ok(m) = ws.read() {
            let Message::Text(text) = m else { continue };
            match serde_json::from_str::<Request>(&text) {
                Ok(Request::Ack) => {
                    // 送っていないぶんまで増やさない
                    let _ = credit.fetch_update(Ordering::AcqRel, Ordering::Acquire, |c| (c < FRAME_CREDIT).then_some(c + 1));
                }
                Ok(Request::Browse { path }) => self.browse(path, &tx, &generation),
                Ok(Request::Machine(c)) => {
                    let _ = self.engine.send(c);
                }
                Err(e) => eprintln!("{}: {e}", say("読めない要求", "Unreadable request")),
            }
        }
        generation.fetch_add(1, Ordering::AcqRel);
        closed.store(true, Ordering::Release);
    }

    /// 棚を見せる。遅いドライブでも他の操作を止めないように、別のスレッドで読む
    fn browse(&self, path: String, tx: &mpsc::SyncSender<Message>, generation: &Arc<AtomicI32>) {
        let mine = generation.fetch_add(1, Ordering::AcqRel) + 1;
        let (library, tx, generation) = (self.library.clone(), tx.clone(), generation.clone());
        std::thread::spawn(move || {
            let (shelf, unknown): (Shelf, Vec<String>) = {
                let mut l = library.lock().unwrap();
                let shelf = l.browse(&path);
                let unknown = shelf.tapes.iter().map(|t| t.id.clone()).filter(|id| l.seconds(id).is_none() && l.path(id).is_some()).collect();
                (shelf, unknown)
            };
            if generation.load(Ordering::Acquire) != mine {
                return;
            }
            let _ = tx.send(json(&serde_json::json!({ "t": "shelf", "shelf": shelf })));
            // 長さは 1 本ずつ調べて、分かったものから送る
            for id in unknown {
                if generation.load(Ordering::Acquire) != mine {
                    return;
                }
                let Some(file) = library.lock().unwrap().path(&id) else { continue };
                let Some(seconds) = crate::media::probe_seconds(&file) else { continue };
                let card = {
                    let mut l = library.lock().unwrap();
                    l.set_seconds(&id, seconds);
                    l.card(&id)
                };
                if tx.send(json(&serde_json::json!({ "t": "card", "card": card }))).is_err() {
                    return;
                }
            }
        });
    }
}

/// `Cmd` を `Deserialize` にするための入れ物 (通信からは作れない)
pub struct Connection(pub Client);

pub fn json(v: &serde_json::Value) -> Message {
    Message::Text(v.to_string().into())
}

/// 映像: `[1, 偶奇, 幅, 高さ, フィールド番号]` + RGBA
pub fn video(frame: &rarvs_ntsc::RgbaFrame, field: u64) -> Message {
    let mut b = Vec::with_capacity(12 + frame.data.len());
    b.extend([1u8, field as u8 & 1, 0, 0]);
    b.extend((frame.width as u16).to_le_bytes());
    b.extend((frame.height as u16).to_le_bytes());
    b.extend((field as u32).to_le_bytes());
    b.extend(&frame.data);
    Message::Binary(Bytes::from(b))
}

/// 音声を整数にするときの上限。テープやデッキを通した音は ±1 を超えることがあり、ここで切ると、
/// 画面側のコンプレッサーでは直せない。画面側の `audio.ts` の `FULL` と同じ値にする
const FULL: f32 = 2.0;

/// 音: `[2, 左の音量, 右の音量, 0]` + (左, 右, 機構) の i16。音量は 0..255 で、テープの音のもの
pub fn audio(tape: &[f32], mechanism: &[f32], levels: [f32; 2]) -> Message {
    let mut b = Vec::with_capacity(4 + mechanism.len() * 6);
    b.extend([2, (levels[0].min(1.0) * 255.0) as u8, (levels[1].min(1.0) * 255.0) as u8, 0]);
    let i = |v: f32| (((v / FULL).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes();
    for (t, m) in tape.chunks_exact(2).zip(mechanism) {
        b.extend(i(t[0]));
        b.extend(i(t[1]));
        b.extend(i(*m));
    }
    Message::Binary(Bytes::from(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_page_is_allowed() {
        let ports = [7390, DEV_PORT];
        assert!(local("127.0.0.1:7390", &ports) && local("localhost:1430", &ports));
        for bad in ["example.com:7390", "127.0.0.1:80", "127.0.0.1", "127.0.0.1.example.com:7390", ""] {
            assert!(!local(bad, &ports), "{bad}");
        }
    }

    #[test]
    fn requests_parse() {
        let r = |s: &str| serde_json::from_str::<Request>(s).unwrap();
        assert!(matches!(r(r#"{"t":"ack"}"#), Request::Ack));
        assert!(matches!(r(r#"{"t":"browse","path":""}"#), Request::Browse { .. }));
        assert!(matches!(r(r#"{"t":"deck","button":"track_up"}"#), Request::Machine(Cmd::Deck { .. })));
        assert!(matches!(r(r#"{"t":"insert","id":"demo-bars"}"#), Request::Machine(Cmd::Insert { .. })));
        assert!(matches!(r(r#"{"t":"cable","to":"s_video"}"#), Request::Machine(Cmd::Cable { to: Some(_) })));
        assert!(matches!(r(r#"{"t":"cable","to":null}"#), Request::Machine(Cmd::Cable { to: None })));
        assert!(matches!(r(r#"{"t":"fetch","url":"x"}"#), Request::Machine(Cmd::Fetch { .. })));
        assert!(matches!(r(r#"{"t":"wall","button":"spout"}"#), Request::Machine(Cmd::Wall { .. })));
        assert!(matches!(r(r#"{"t":"wire","on":true}"#), Request::Machine(Cmd::Wire { on: true })));
        assert!(matches!(r(r#"{"t":"unbox"}"#), Request::Machine(Cmd::Unbox)));
        assert!(matches!(r(r#"{"t":"quality","light":true}"#), Request::Machine(Cmd::Quality { light: true })));
        assert!(matches!(r(r#"{"t":"stream","to":{"on":true,"framing":"set","look":{"format":"svhs","speed":"ep"}}}"#), Request::Machine(Cmd::Stream { .. })));
        assert!(matches!(r(r#"{"t":"source","to":"line"}"#), Request::Machine(Cmd::Source { .. })));
        assert!(matches!(r(r#"{"t":"pick","at":1,"name":"x"}"#), Request::Machine(Cmd::Pick { at: 1, .. })));
        assert!(matches!(r(r#"{"t":"picture","to":{"color":3}}"#), Request::Machine(Cmd::Picture { .. })));
        assert!(matches!(r(r#"{"t":"screen","to":{"volume":9,"mute":false,"brightness":15,"overscan":5,"yc":"3d","fit":"normal"}}"#), Request::Machine(Cmd::Screen { .. })));
        assert!(matches!(r(r#"{"t":"reset"}"#), Request::Machine(Cmd::Reset)));
        assert!(matches!(r(r#"{"t":"hold","id":null}"#), Request::Machine(Cmd::Hold { id: None })));
        assert!(serde_json::from_str::<Request>(r#"{"t":"drop"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"t":"connect"}"#).is_err());
    }
}
