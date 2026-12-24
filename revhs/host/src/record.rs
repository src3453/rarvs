//! 録画。壁の箱から来た絵と音を、テープの入った場所 (スロット) の動画ファイルに書く。
//!
//! 録っているあいだは、映像と音声を別々の作業用ファイルに書き、止めたときに 1 つの動画にまとめる。
//! 途中から録り直したときは、前の録画の残る部分とつなぐ。映像は [`GOP`] 枚ごとに区切ってあり、
//! どの区切りでも、圧縮し直さずに切ってつなげる。

use crate::library::{Library, Loaded};
use crate::media::{FIELD_RATE, HEIGHT, SAMPLE_RATE, WIDTH, background, tool};
use crate::words::say;
use rarvs_ntsc::RgbFrame;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

/// 録画をつなげる単位 [トラック]。録り始めは、この区切りまで少し戻る
pub const GOP: i64 = 30;
/// 書くのを待たせておける長さ [フィールド]
const QUEUE: usize = 90;
/// このデッキで録った動画に付ける印。ほかの動画には重ねて録らない
const MARK: &str = "reVHS";
const RATE: &str = "60000/1001";

struct Field {
    /// 映像が追いつかずに飛ばしたぶんも合わせた、枚数
    count: u32,
    /// None なら、信号が来ていない
    frame: Option<Arc<RgbFrame>>,
    sound: Vec<f32>,
}

/// 録画のあとの、デッキに入れ直すテープと、うまくいかなかったわけ
pub type Saved = (Result<Loaded, String>, Option<String>);

/// 録っている途中の 1 本。捨てても、そこまでのぶんは保存される
pub struct Recorder {
    tx: mpsc::SyncSender<Field>,
    broken: Arc<AtomicBool>,
    saved: mpsc::Receiver<Saved>,
    /// 書くほうが追いつかず、まだ渡せていないぶん
    late: Option<Field>,
    pub paused: bool,
}

impl Recorder {
    /// テープ `id` の `start` トラック目から録り始める
    pub fn start(library: &Arc<Mutex<Library>>, id: &str, start: i64) -> Self {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let (done, saved) = mpsc::channel();
        let broken = Arc::new(AtomicBool::new(false));
        let out = {
            let mut l = library.lock().unwrap();
            l.busy.insert(id.to_owned());
            l.slot_path(id)
        };
        let (library, id, failed) = (library.clone(), id.to_owned(), broken.clone());
        std::thread::spawn(move || {
            let made = out.ok_or_else(|| "?".to_owned()).and_then(|out| {
                let take = Take::new(&out, start);
                let n = write(&take, rx).inspect_err(|_| failed.store(true, Ordering::Release))?;
                take.join(n)
            });
            finish(&library, &id, &made);
            let _ = done.send((Library::load(&library, &id), made.err()));
        });
        Self { tx, broken, saved, late: None, paused: false }
    }

    /// 1 フィールドぶんを渡す。デッキは待たせない
    pub fn push(&mut self, frame: Option<Arc<RgbFrame>>, sound: &[f32]) {
        let (count, mut all) = self.late.take().map_or((0, Vec::new()), |f| (f.count, f.sound));
        all.extend(sound);
        self.late = match self.tx.try_send(Field { count: count + 1, frame, sound: all }) {
            Ok(()) => None,
            Err(mpsc::TrySendError::Full(f) | mpsc::TrySendError::Disconnected(f)) => Some(f),
        };
    }

    /// 書けなくなった
    pub fn broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    /// 録り終える。まとめ終わると、返した口に知らせが来る
    pub fn finish(self) -> mpsc::Receiver<Saved> {
        let Self { tx, late, saved, .. } = self;
        if let Some(f) = late {
            // 書くほうが空くまで待つので、デッキとは別に渡す
            std::thread::spawn(move || tx.send(f));
        }
        saved
    }
}

/// 録ったものを棚に反映し、テープを空ける
fn finish(library: &Mutex<Library>, id: &str, made: &Result<i64, String>) {
    let mut l = library.lock().unwrap();
    l.look(id);
    if let Ok(tracks) = made {
        l.set_seconds(id, *tracks as f64 / FIELD_RATE);
        l.update(id, |m| m.year = None);
    }
    l.busy.remove(id);
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("ffmpeg: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

fn ffmpeg(dir: &Path) -> Command {
    let mut c = background(tool("ffmpeg"));
    // 作業用のファイルは名前だけで渡すので、パスの中の記号に左右されない
    c.current_dir(dir).args(["-hide_banner", "-loglevel", "error", "-y"]);
    c
}

fn time(track: f64) -> String {
    format!("{:.6}", track / FIELD_RATE)
}

/// 作業用のファイルと、まとめた先
struct Take {
    out: PathBuf,
    dir: PathBuf,
    start: i64,
    /// 作業用のファイルの名前の頭。落ちたあとに続きができるように、始まりの位置も入れる
    stem: String,
}

impl Take {
    fn new(out: &Path, start: i64) -> Self {
        let slot = out.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self { out: out.to_owned(), dir: out.parent().unwrap_or(Path::new("")).to_owned(), start, stem: format!("{slot}.{start}.{}", crate::library::now()) }
    }

    fn name(&self, part: &str) -> String {
        format!("{}.{part}", self.stem)
    }

    /// 録ったぶん (`n` トラック) を前の録画とつないで、動画にする。全体のトラック数を返す
    fn join(&self, n: i64) -> Result<i64, String> {
        let old = if self.out.exists() { tracks(&self.out).ok_or("ffprobe")? } else { 0 };
        let (start, end) = (self.start.min(old), self.start.min(old) + n);
        let old_name = self.out.file_name().unwrap_or_default();
        let (head, body, tail) = (self.name("head.h264"), self.name("part.h264"), self.name("tail.h264"));
        let mut pictures = vec![body.as_str()];
        // 音声: 残るところを標本の数で切り出してから、つなぐ
        let sample = |track: i64| (track as f64 * SAMPLE_RATE / FIELD_RATE).round() as i64;
        let cut = |from: &str, a: i64, b: i64, to: &str| {
            format!("[{from}:a]aresample=48000,apad,atrim=start_sample={}:end_sample={},asetpts=PTS-STARTPTS[{to}];", sample(a), sample(b))
        };
        let mut sounds = String::new();
        let mut names = String::new();
        if start > 0 {
            run(ffmpeg(&self.dir).arg("-i").arg(old_name).args(["-map", "0:v:0", "-c", "copy", "-frames:v", &start.to_string(), "-f", "h264", &head]))?;
            pictures.insert(0, &head);
            sounds += &cut("2", 0, start, "h");
            names += "[h]";
        }
        sounds += &cut("1", 0, n, "b");
        names += "[b]";
        if end < old {
            // 区切りの少し後ろを指すと、その区切りから写る
            let at = time(end as f64 + 0.5);
            run(ffmpeg(&self.dir).args(["-ss", &at, "-i"]).arg(old_name).args(["-map", "0:v:0", "-c", "copy", "-f", "h264", &tail]))?;
            pictures.push(&tail);
            sounds += &cut(if start > 0 { "3" } else { "2" }, end, old, "t");
            names += "[t]";
        }
        let count = pictures.len();
        let whole = self.name("whole.mp4");
        let mut c = ffmpeg(&self.dir);
        c.args(["-f", "h264", "-framerate", RATE, "-i", &format!("concat:{}", pictures.join("|")), "-i", &self.name("part.flac")]);
        for _ in 1..count {
            c.arg("-i").arg(old_name);
        }
        c.args(["-filter_complex", &format!("{sounds}{names}concat=n={count}:v=0:a=1[a]"), "-map", "0:v:0", "-map", "[a]"])
            // つなぎ目で時刻の数え方が乱れるので、1 枚目から数え直す
            .args(["-c:v", "copy", "-bsf:v", "setts=ts=N*1001/(60000*TB):duration=1001/(60000*TB)"])
            .args(["-c:a", "aac", "-b:a", "192k", "-metadata", &format!("comment={MARK}"), "-movflags", "+faststart", &whole]);
        run(&mut c)?;
        // 写真を作っている途中などで開かれていると、置き換えられないことがある
        let mut left = 50;
        while let Err(e) = std::fs::rename(self.dir.join(&whole), &self.out) {
            left -= 1;
            if left == 0 {
                return Err(e.to_string());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        for part in [&head, &body, &tail, &self.name("part.flac")] {
            let _ = std::fs::remove_file(self.dir.join(part));
        }
        Ok(old.max(end))
    }
}

fn pipe(cmd: &mut Command) -> Result<Child, String> {
    cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("ffmpeg: {e}"))
}

/// 映像の圧縮のしかた。x264 の入っていない (LGPL 版の) ffmpeg では OpenH264 を使う。
/// どちらも、`-g` の枚数ごとに区切り、前後の区切りの絵を参照しない
fn encoder() -> &'static [&'static str] {
    static CHOSEN: OnceLock<&[&str]> = OnceLock::new();
    CHOSEN.get_or_init(|| {
        let list = background(tool("ffmpeg")).args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).output();
        if list.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(" libx264 ")) {
            &["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-threads", "4", "-keyint_min", "30", "-sc_threshold", "0", "-x264-params", "open-gop=0:slices=1"]
        } else {
            &["-c:v", "libopenh264", "-rc_mode", "off"]
        }
    })
}

/// 渡されたものを、口が閉じるまで書く。書いたトラック数 ([`GOP`] の倍数) を返す
fn write(take: &Take, rx: mpsc::Receiver<Field>) -> Result<i64, String> {
    let failed = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(&take.dir).map_err(failed)?;
    let gop = GOP.to_string();
    let mut video = pipe(
        ffmpeg(&take.dir)
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{WIDTH}x{HEIGHT}"), "-framerate", RATE, "-i", "-"])
            // 画素は正方でなく、全体で 4:3
            .args(["-vf", &format!("scale=out_color_matrix=bt601:out_range=tv,format=yuv420p,setsar=sar={}/{}:max=10000", HEIGHT * 4, WIDTH * 3)])
            .args(encoder())
            .args(["-g", &gop, "-bf", "0", "-f", "h264", &take.name("part.h264")]),
    )?;
    let mut audio = pipe(ffmpeg(&take.dir).args(["-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "-", "-c:a", "flac", &take.name("part.flac")]))?;
    let (Some(mut pictures), Some(mut sounds)) = (video.stdin.take(), audio.stdin.take()) else { return Err("ffmpeg".into()) };
    let black = vec![0u8; WIDTH * HEIGHT * 3];
    let mut n = 0;
    let mut last = None;
    let wrote = || -> std::io::Result<()> {
        for f in rx {
            for _ in 0..f.count {
                pictures.write_all(f.frame.as_ref().map_or(&black, |f| &f.data))?;
                n += 1;
            }
            let bytes: Vec<u8> = f.sound.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
            sounds.write_all(&bytes)?;
            last = f.frame;
        }
        // 区切りまで、最後の絵で埋める
        while n == 0 || n % GOP != 0 {
            pictures.write_all(last.as_ref().map_or(&black, |f| &f.data))?;
            n += 1;
        }
        Ok(())
    };
    let result = wrote();
    drop((pictures, sounds));
    let ended = [video.wait(), audio.wait()].into_iter().all(|s| s.is_ok_and(|s| s.success()));
    if result.is_err() || !ended {
        return Err(say("録画を書き込めません", "Cannot write the recording").to_owned());
    }
    Ok(n)
}

fn probe(path: &Path, entries: &str, extra: &[&str]) -> Option<serde_json::Value> {
    let out = background(tool("ffprobe"))
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", entries, "-of", "json"])
        .args(extra)
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// 動画の映像の枚数
fn tracks(path: &Path) -> Option<i64> {
    probe(path, "stream=nb_frames", &[])?["streams"][0]["nb_frames"].as_str()?.parse().ok()
}

/// このデッキで録った動画か
pub fn ours(path: &Path) -> bool {
    probe(path, "format_tags=comment", &[]).is_some_and(|v| v["format"]["tags"]["comment"] == MARK)
}

/// 録画の途中で終わってしまったときの作業用ファイルを、動画にまとめる
pub fn recover(library: &Arc<Mutex<Library>>) {
    // 録り始めに待たせないように、先に調べておく
    std::thread::spawn(encoder);
    let dir = library.lock().unwrap().recordings();
    let mut takes = Vec::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".part.h264") else { continue };
        let mut words = stem.split('.');
        let (Some(slot), Some(start), Some(at)) = (words.next(), words.next().and_then(|s| s.parse().ok()), words.next().and_then(|s| s.parse::<u64>().ok())) else { continue };
        takes.push((at, Take { out: dir.join(format!("{slot}.mp4")), dir: dir.clone(), start, stem: stem.to_owned() }));
    }
    if takes.is_empty() {
        return;
    }
    takes.sort_by_key(|t| t.0);
    let ids: Vec<String> = takes.iter().map(|t| Library::id_of(&t.1.out)).collect();
    library.lock().unwrap().busy.extend(ids.iter().cloned());
    let library = library.clone();
    std::thread::spawn(move || {
        for (i, ((_, take), id)) in takes.iter().zip(&ids).enumerate() {
            let made = take.mend().and_then(|n| take.join(n));
            if let Err(e) = &made {
                eprintln!("{} ({}): {e}", say("途中で終わった録画を直せません", "Cannot recover an interrupted recording"), take.stem);
            }
            finish(&library, id, &made);
            // 同じテープの続きがあれば、まだ空けない
            if ids[i + 1..].contains(id) {
                library.lock().unwrap().busy.insert(id.clone());
            }
        }
    });
}

impl Take {
    /// 途中で切れた映像を、最後の区切りまでにする
    fn mend(&self) -> Result<i64, String> {
        let part = self.name("part.h264");
        let read = probe(&self.dir.join(&part), "stream=nb_read_packets", &["-count_packets"]);
        let read = read.and_then(|v| v["streams"][0]["nb_read_packets"].as_str()?.parse::<i64>().ok()).unwrap_or(0);
        // 最後の 1 枚は、書きかけかもしれない
        let n = (read - 1).max(0) / GOP * GOP;
        if n == 0 {
            // 残すほど録れていない
            for p in [&part, &self.name("part.flac")] {
                let _ = std::fs::remove_file(self.dir.join(p));
            }
            return Err(say("録画が短すぎます", "The recording is too short").into());
        }
        let mended = self.name("mend.h264");
        run(ffmpeg(&self.dir).args(["-framerate", RATE, "-i", &part, "-c", "copy", "-frames:v", &n.to_string(), "-f", "h264", &mended]))?;
        std::fs::rename(self.dir.join(mended), self.dir.join(part)).map_err(|e| e.to_string())?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::Reel;
    use rarvs_tape::deck::LineSource;
    use std::time::Instant;

    fn shelf(name: &str) -> (PathBuf, Arc<Mutex<Library>>, String) {
        let dir = std::env::temp_dir().join(format!("revhs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut l = Library::open_at(&dir);
        let id = l.slot(3);
        (dir, Arc::new(Mutex::new(l)), id)
    }

    /// 1 色の絵と、その濃さに合わせた大きさの音
    fn field(level: u8) -> (Arc<RgbFrame>, Vec<f32>) {
        let mut f = RgbFrame::new(WIDTH, HEIGHT);
        f.data.fill(level);
        (Arc::new(f), vec![level as f32 / 510.0; 1600])
    }

    fn take(library: &Arc<Mutex<Library>>, id: &str, start: i64, levels: &[u8]) -> Reel {
        let r = Recorder::start(library, id, start);
        let mut owed = 0.0;
        for l in levels {
            let (f, s) = field(*l);
            owed += SAMPLE_RATE / FIELD_RATE;
            let n = owed as usize;
            owed -= n as f64;
            let sound = vec![s[0]; n * 2];
            // 実時間より速く渡すので、書けるまで待つ
            r.tx.send(Field { count: 1, frame: Some(f), sound }).unwrap();
        }
        let (loaded, trouble) = r.finish().recv().unwrap();
        assert_eq!(trouble, None);
        let l = loaded.unwrap();
        assert!(!l.protected, "自分で録ったテープには、重ねて録れる");
        l.reel
    }

    fn levels(reel: &mut Reel, tracks: &[i64]) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for &track in tracks {
            let t = Instant::now();
            loop {
                reel.request(track as f64, 1.0);
                if reel.ready(track as f64) {
                    break;
                }
                assert!(t.elapsed().as_secs() < 20, "読めない");
                std::thread::sleep(Duration::from_millis(5));
            }
            let lines: Vec<_> = (0..HEIGHT).map(|line| Some(LineSource { track, line })).collect();
            let mut f = RgbFrame::new(WIDTH, HEIGHT);
            reel.compose(&lines, &mut f);
            let mut a = [0.0f32; 2];
            // トラックの真ん中の音
            reel.audio(crate::media::sample_at(track as f64 + 0.5), &mut a);
            out.push((f.data[(240 * WIDTH + 377) * 3] as i32, (a[0] * 510.0).round() as i32));
        }
        out
    }

    fn close(got: &[(i32, i32)], want: &[i32]) {
        assert_eq!(got.len(), want.len());
        // 圧縮した音声の切れ目は少し揺れる
        assert!(got.iter().zip(want).all(|((v, a), w)| (v - w).abs() <= 3 && (a - w).abs() <= 25), "{got:?} / {want:?}");
    }

    /// 録って、途中に重ねて、終わりに足す (ffmpeg が必要)
    #[test]
    fn takes_join_on_the_tape() {
        let (dir, library, id) = shelf("record");
        let mut reel = take(&library, &id, 0, &[60; 115]);
        assert_eq!(reel.recorded_end(), 120, "区切りまで埋める");
        assert_eq!(reel.end(), (7200.0 * FIELD_RATE).floor(), "残りは、何も録っていないテープ");
        close(&levels(&mut reel, &[2, 60, 110]), &[60, 60, 60]);
        let mut reel = take(&library, &id, 60, &[200; 30]);
        assert_eq!(reel.recorded_end(), 120);
        close(&levels(&mut reel, &[2, 57, 62, 87, 92, 110]), &[60, 60, 200, 200, 60, 60]);
        let mut reel = take(&library, &id, 120, &[120; 40]);
        assert_eq!(reel.recorded_end(), 180);
        let out = dir.join("recordings/tape-03.mp4");
        let packets = probe(&out, "packet=pts_time:stream=display_aspect_ratio", &[]).unwrap();
        for (i, p) in packets["packets"].as_array().unwrap().iter().enumerate() {
            let at: f64 = p["pts_time"].as_str().unwrap().parse().unwrap();
            assert!((at - i as f64 / FIELD_RATE).abs() < 1e-4, "{i} 枚目が {at} 秒");
        }
        assert_eq!(packets["streams"][0]["display_aspect_ratio"], "4:3");
        close(&levels(&mut reel, &[57, 62, 92, 110, 122, 155]), &[60, 200, 60, 60, 120, 120]);
        // 絵は、区切りの 1 枚までずれない
        let seen: Vec<i32> = levels(&mut reel, &[59, 60, 89, 90, 119, 120]).iter().map(|l| l.0).collect();
        assert!(seen.iter().zip([60, 200, 200, 60, 60, 120]).all(|(a, b)| (a - b).abs() <= 3), "{seen:?}");
        drop(reel);
        let left: Vec<_> = std::fs::read_dir(dir.join("recordings")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["tape-03.mp4"], "作業用のファイルは残らない");
        assert!(library.lock().unwrap().busy.is_empty());
        let card = library.lock().unwrap().card(&id).unwrap();
        assert!(card.photo && card.seconds == Some(7200.0), "{card:?}");
        // ほかの動画を置いたら、つめの折れたテープになる
        run(background(tool("ffmpeg")).args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=red:s=64x48:d=1"]).arg(dir.join("recordings/tape-03.mp4"))).unwrap();
        assert!(Library::load(&library, &id).unwrap().protected);
        // ファイルを片付けると、空のテープに戻る
        std::fs::remove_file(dir.join("recordings/tape-03.mp4")).unwrap();
        let blank = Library::load(&library, &id).unwrap();
        assert!(!blank.protected && blank.reel.recorded_end() == 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 途中で落ちても、次に開いたときに、そこまでの録画が残る (ffmpeg が必要)
    #[test]
    fn an_interrupted_take_is_recovered() {
        let (dir, library, id) = shelf("recover");
        let out = library.lock().unwrap().slot_path(&id).unwrap();
        let (tx, rx) = mpsc::sync_channel(200);
        for _ in 0..100 {
            let (frame, sound) = field(90);
            tx.send(Field { count: 1, frame: Some(frame), sound }).unwrap();
        }
        drop(tx);
        let t = Take::new(&out, 0);
        assert_eq!(write(&t, rx), Ok(120));
        // 書きかけのところで切れる
        let part = t.dir.join(t.name("part.h264"));
        let data = std::fs::read(&part).unwrap();
        std::fs::write(&part, &data[..data.len() * 9 / 10]).unwrap();
        recover(&library);
        let mut reel = Library::load(&library, &id).unwrap().reel;
        assert!((30..120).contains(&reel.recorded_end()) && reel.recorded_end() % GOP == 0, "{}", reel.recorded_end());
        close(&levels(&mut reel, &[10, 25]), &[90, 90]);
        drop(reel);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
