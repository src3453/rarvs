//! 部屋の隅の段ボール箱。ラベルに書かれた YouTube の URL を yt-dlp で取り寄せて、テープにする。
//!
//! 動画は [`youtube_dir`] に残るので、受け取ったあとは棚の「YouTube」の箱からも出せる。

use crate::library::{Library, now, youtube_dir};
use crate::media::{background, probe_seconds, tool};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, mpsc};

/// yt-dlp の出力のうち、こちらが読む行の頭
const PROGRESS: &str = "revhs-progress ";
const TITLE: &str = "revhs-title ";
const FILE: &str = "revhs-file ";

/// 取り寄せられなかった理由。文面は画面側が決める
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// yt-dlp が見つからない
    Missing,
    /// YouTube の動画の URL ではない
    Url,
    /// 放送中か、これから始まる
    Live,
    /// yt-dlp が失敗した
    Failed,
    /// 届いたが、映像として読めない
    Unreadable,
}

/// 画面に送る、箱の様子
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    #[default]
    Empty,
    Busy {
        title: Option<String>,
        /// 0..100
        percent: u8,
    },
    Tape {
        id: String,
    },
    Error {
        kind: Trouble,
        detail: String,
    },
}

type Failure = (Trouble, String);

enum News {
    Title(String),
    Percent(u8),
    Done(Result<String, Failure>),
}

/// 動いている yt-dlp。捨てると止まる
struct Job {
    news: mpsc::Receiver<News>,
    /// None なら、始まる前か終わった後
    child: Arc<Mutex<Slot>>,
}

#[derive(Default)]
struct Slot {
    child: Option<Child>,
    cancelled: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        let mut slot = self.child.lock().unwrap();
        slot.cancelled = true;
        if let Some(mut c) = slot.child.take() {
            // 配布されている yt-dlp.exe は、本体を子プロセスとして動かすので、まとめて止める
            #[cfg(windows)]
            let _ = background("taskkill".into())
                .args(["/T", "/F", "/PID", &c.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[derive(Default)]
pub struct Parcel {
    status: Status,
    job: Option<Job>,
}

impl Parcel {
    pub fn status(&self) -> &Status {
        &self.status
    }

    /// 箱から出ているテープ
    pub fn tape(&self) -> Option<String> {
        match &self.status {
            Status::Tape { id } => Some(id.clone()),
            _ => None,
        }
    }

    pub fn order(&mut self, url: &str, library: &Arc<Mutex<Library>>) {
        self.clear();
        let Some(url) = youtube(url) else {
            self.status = Status::Error { kind: Trouble::Url, detail: String::new() };
            return;
        };
        self.status = Status::Busy { title: None, percent: 0 };
        let (tx, news) = mpsc::channel();
        let child = Arc::new(Mutex::new(Slot::default()));
        let (library, slot) = (library.clone(), child.clone());
        std::thread::spawn(move || {
            let done = download(&url, &youtube_dir(), &slot, &tx).and_then(|got| shelve(got, &library));
            let _ = tx.send(News::Done(done));
        });
        self.job = Some(Job { news, child });
    }

    /// 取り寄せをやめて、箱を空にする
    pub fn clear(&mut self) {
        if let Some(job) = self.job.take() {
            // 止め終わるまで待つと、デッキの動きが途切れる
            std::thread::spawn(move || drop(job));
        }
        self.status = Status::Empty;
    }

    /// 知らせを受け取る。届いたときだけ、そのテープを返す
    pub fn step(&mut self) -> Option<String> {
        loop {
            let news = match self.job.as_ref()?.news.try_recv() {
                Ok(n) => n,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(_) => News::Done(Err((Trouble::Failed, String::new()))),
            };
            match (news, &mut self.status) {
                (News::Title(t), Status::Busy { title, .. }) => *title = Some(t),
                (News::Percent(p), Status::Busy { percent, .. }) => *percent = p.max(*percent),
                (News::Done(r), status) => {
                    self.job = None;
                    *status = match r {
                        Ok(id) => Status::Tape { id },
                        Err((kind, detail)) => Status::Error { kind, detail },
                    };
                    return self.tape();
                }
                _ => {}
            }
        }
    }
}

/// YouTube の URL なら、頭に https:// を補って返す
fn youtube(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let known = ["youtube.com", "youtu.be", "youtube-nocookie.com"]
        .iter()
        .any(|k| host.strip_suffix(k).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')));
    let named = rest.len() > host.len() + 1;
    (known && named && !rest.contains(|c: char| c.is_whitespace() || c.is_control())).then(|| format!("https://{rest}"))
}

/// yt-dlp の場所。環境変数 `REVHS_YTDLP` のファイル → 実行ファイルの隣 → PATH
fn program() -> PathBuf {
    std::env::var_os("REVHS_YTDLP").map_or_else(|| tool("yt-dlp"), PathBuf::from)
}

/// 映像、音声の順に落ちてくるので、映像を 9 割と数える
fn overall(file: usize, percent: f64) -> u8 {
    let (from, span) = if file == 0 { (0.0, 0.9) } else { (90.0, 0.1) };
    (from + percent.clamp(0.0, 100.0) * span).min(99.0) as u8
}

struct Got {
    path: PathBuf,
    title: Option<String>,
}

fn download(url: &str, dir: &Path, slot: &Mutex<Slot>, tx: &mpsc::Sender<News>) -> Result<Got, Failure> {
    let failed = |e: std::io::Error| (Trouble::Failed, e.to_string());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let mut cmd = background(program());
    // 画面は 480 本なので、それ以上の細かさは要らない。H.264 は早送りで並べて読んでも軽い
    cmd.args(["--ignore-config", "--no-playlist", "--playlist-items", "1", "--match-filters", "live_status!=is_live & live_status!=is_upcoming"])
        .args(["-f", "bv*+ba/b", "-S", "res:480,vcodec:h264,acodec:aac", "--merge-output-format", "mp4/mkv"])
        // 録画したのは今なので、ファイルの日付を配信元に合わせない
        .args(["--no-mtime", "--windows-filenames", "-o", "%(title).80B [%(id)s].%(ext)s"])
        .args(["--encoding", "utf-8", "--color", "never", "--newline", "--progress"])
        .args(["--progress-template", &format!("download:{PROGRESS}%(progress.filename)s\t%(progress._percent_str)s")])
        .args(["--print", &format!("before_dl:{TITLE}%(title)s"), "--print", &format!("after_move:{FILE}%(filepath)s")]);
    let ffmpeg = tool("ffmpeg");
    if ffmpeg.is_absolute() {
        cmd.arg("--ffmpeg-location").arg(ffmpeg);
    }
    cmd.args(["--", url]).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());

    let (out, err) = {
        let mut slot = slot.lock().unwrap();
        if slot.cancelled {
            return Err((Trouble::Failed, String::new()));
        }
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => (Trouble::Missing, String::new()),
            _ => failed(e),
        })?;
        let pipes = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        slot.child = Some(child);
        pipes
    };
    // 片方だけ読んでいると、もう片方が詰まって止まる
    let errors = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = BufReader::new(err).read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let (mut title, mut path, mut files) = (None, None, Vec::<String>::new());
    let mut lines = BufReader::new(out);
    let mut raw = Vec::new();
    while lines.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
        let line = String::from_utf8_lossy(&raw).trim().to_owned();
        raw.clear();
        if let Some((name, p)) = line.strip_prefix(PROGRESS).and_then(|r| r.split_once('\t')) {
            let file = files.iter().position(|f| f == name).unwrap_or_else(|| {
                files.push(name.to_owned());
                files.len() - 1
            });
            if let Ok(p) = p.trim().trim_end_matches('%').parse() {
                let _ = tx.send(News::Percent(overall(file, p)));
            }
        } else if let Some(t) = line.strip_prefix(TITLE) {
            title = Some(t.to_owned());
            let _ = tx.send(News::Title(t.to_owned()));
        } else if let Some(f) = line.strip_prefix(FILE) {
            // 棚から見たときと同じ場所の書き方にそろえる (テープの鍵になる)
            path = Path::new(f).file_name().map(|n| dir.join(n));
        }
    }
    let errors = errors.join().unwrap_or_default();
    let child = slot.lock().unwrap().child.take();
    let ok = child.is_some_and(|mut c| c.wait().is_ok_and(|s| s.success()));
    match path.filter(|p| p.is_file()) {
        Some(path) => Ok(Got { path, title }),
        // 放送中の動画は、失敗ではなく飛ばしたことになる
        None if ok => Err((Trouble::Live, String::new())),
        None => Err((Trouble::Failed, reason(&errors))),
    }
}

/// yt-dlp の最後の `ERROR:` の行
fn reason(errors: &str) -> String {
    let line = errors.lines().rev().find_map(|l| l.trim().strip_prefix("ERROR:"));
    line.or_else(|| errors.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or_default().trim().chars().take(400).collect()
}

/// 届いた動画に題を書いて、テープにする
fn shelve(got: Got, library: &Mutex<Library>) -> Result<String, Failure> {
    let seconds = probe_seconds(&got.path).ok_or((Trouble::Unreadable, String::new()))?;
    let mut l = library.lock().unwrap();
    let id = l.adopt(&got.path).ok_or((Trouble::Unreadable, String::new()))?.id;
    l.set_seconds(&id, seconds);
    l.update(&id, |m| (m.fetched, m.used) = (true, now()));
    if let Some(t) = got.title {
        // 前に届いて書き直したラベルは、そのまま残す
        l.update(&id, |m| {
            m.label.get_or_insert_with(|| t.chars().filter(|c| !c.is_control()).take(60).collect());
        });
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_youtube_is_ordered() {
        for (given, want) in [
            (" https://www.youtube.com/watch?v=abc ", "https://www.youtube.com/watch?v=abc"),
            ("youtu.be/abc?t=3", "https://youtu.be/abc?t=3"),
            ("http://m.youtube.com/shorts/abc", "https://m.youtube.com/shorts/abc"),
        ] {
            assert_eq!(youtube(given).as_deref(), Some(want));
        }
        for bad in ["", "abc", "https://youtube.com/", "https://notyoutube.com/watch?v=a", "https://youtube.com.example/a", "--exec x youtu.be/a", "file:///c:/a", "youtu.be/a b"] {
            assert_eq!(youtube(bad), None, "{bad}");
        }
    }

    #[test]
    fn progress_never_reaches_the_end_early() {
        assert_eq!([overall(0, 0.0), overall(0, 100.0), overall(1, 50.0), overall(1, 100.0)], [0, 90, 95, 99]);
    }

    #[test]
    fn the_reason_is_the_last_error() {
        assert_eq!(reason("WARNING: old\nERROR: [youtube] a: Private video\n\n"), "[youtube] a: Private video");
        assert_eq!(reason(""), "");
    }
}
