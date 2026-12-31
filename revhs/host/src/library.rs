//! 棚。フォルダが 1 段の棚で、動画ファイル 1 つがテープ 1 本、サブフォルダは棚に置いた箱になる。
//!
//! 巻き位置・傷み・ラベルの文字は、動画ファイルには触れずに別の場所へ書いておく。
//!
//! 一番上の棚には、録画できるテープを置く場所 (スロット) がある。`recordings` フォルダの `tape-01.mp4` が 1 番のテープの中身で、
//! ファイルがなければ空のテープになる。

use crate::media::{Reel, probe_seconds};
use crate::osd::Settings;
use crate::stream::Stream;
use crate::tv::TvSettings;
use crate::words::say;
use rarvs_tape::deck::TapeSpeed;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const VIDEO: &[&str] = &[
    "mp4", "mkv", "mov", "avi", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "mts", "wmv", "flv", "vob", "3gp", "ogv", "mxf", "dv",
];
/// 1 段に並べる数の上限
const LIMIT: usize = 3000;
/// 録画できるテープ (T-120) の、標準での長さ [秒]
const T120: f64 = 7200.0;
/// 録画できるテープの本数の上限。棚の 1 段に並ぶ数
pub const SLOTS: u32 = 28;

/// 題と添え書き
type Words = (&'static str, &'static str);

/// 棚に最初からあるテープ: (名前, 日本語の題と添え書き, 英語の題と添え書き, 傷み, 録画した年)
const DEMOS: [(&str, Words, Words, f32, i32); 7] = [
    ("bars", ("調整用テープ", "カラーバー 1kHz"), ("Alignment Tape", "color bars, 1 kHz"), 0.0, 1995),
    ("fireworks", ("花火大会", "'91 8/10 川べりにて"), ("Fireworks", "Aug 10 '91, by the river"), 42.0, 1991),
    ("highway", ("深夜の環状線", "ドライブ用"), ("Late-Night Loop Line", "for driving"), 18.0, 1993),
    ("sunset", ("海 夕日", "環境ビデオ"), ("Sunset at Sea", "ambient video"), 12.0, 1990),
    ("cg", ("CG デモリール", "RENDER '87"), ("CG Demo Reel", "RENDER '87"), 34.0, 1987),
    ("weather", ("天気予報", "消すな!!"), ("Weather Forecast", "DO NOT ERASE!!"), 55.0, 1989),
    ("aquarium", ("熱帯魚", "店頭用"), ("Tropical Fish", "for the shop window"), 26.0, 1992),
];

/// カセットの種類。S-VHS は輝度の搬送波を上げて、細かいところまで記録する
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Vhs,
    Svhs,
}

/// テープごとに覚えておくこと
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// 巻き位置 [トラック]
    pub pos: f64,
    /// 傷み (0..100)。再生するほど増える
    pub wear: f32,
    pub plays: u32,
    /// 書き直したラベル
    pub label: Option<String>,
    /// 書き換えた録画の年。None なら元の年 (ファイルの更新年)
    pub year: Option<i32>,
    /// 書き換えた録画の速さ。None なら長さから決めた速さ
    pub speed: Option<TapeSpeed>,
    pub format: Format,
    /// 段ボール箱で取り寄せた動画か。古くなったら消してよい
    pub fetched: bool,
    /// 最後にデッキに入っていた (取り寄せた) 時刻 [Unix 秒]
    pub used: u64,
    /// 調べてある長さ [秒] と、そのときのファイルの更新時刻
    seconds: Option<f64>,
    stamp: u64,
}

#[derive(Clone, Debug)]
enum Origin {
    Demo(&'static str),
    File(PathBuf),
    /// 録画できるテープ。動画がまだなければ (`size` が 0)、空のテープ
    Slot(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Tape {
    pub id: String,
    origin: Origin,
    /// 日本語と英語。ファイルなら、どちらも同じ
    title: [String; 2],
    note: [String; 2],
    /// ファイルの更新時刻 [Unix 秒]
    stamp: u64,
    size: u64,
    year: i32,
}

/// 画面に送るテープの情報
#[derive(Clone, Debug, Serialize)]
pub struct TapeCard {
    pub id: String,
    pub title: String,
    pub note: String,
    /// 録画した年。ラベルの焼け具合にも使う
    pub year: i32,
    /// 録画の速さ。長さを調べ終わるまでは、書き換えていなければ標準
    pub speed: TapeSpeed,
    pub format: Format,
    /// 調べ終わるまでは None
    pub seconds: Option<f64>,
    /// 巻き位置 (0 = 巻き戻してある、1 = 終わりまで巻いてある)
    pub wound: f32,
    pub wear: f32,
    pub plays: u32,
    /// ラベルに貼る写真があるか
    pub photo: bool,
    pub folder: String,
    pub size: u64,
    /// 段ボール箱で取り寄せたもの
    pub ordered: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Folder {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Shelf {
    pub path: String,
    pub name: String,
    /// 1 つ上。一番上の棚なら None
    pub parent: Option<String>,
    pub folders: Vec<Folder>,
    pub tapes: Vec<TapeCard>,
    pub error: Option<String>,
}

pub struct Library {
    file: PathBuf,
    memory: HashMap<String, Memory>,
    tapes: HashMap<String, Tape>,
    dirty: bool,
    settings: Saved,
    /// 録っているか、録ったものをまとめているテープ
    pub busy: HashSet<String>,
}

/// `settings.json` の中身
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Saved {
    /// デッキのメニューの設定
    #[serde(flatten)]
    deck: Settings,
    #[serde(default)]
    tv: TvSettings,
    #[serde(default)]
    stream: Stream,
}

/// はじめの録画の速さ。T-120 に標準で入りきらない長さは 3 倍で録ってある
fn usual_speed(seconds: f64) -> TapeSpeed {
    if seconds > 7500.0 { TapeSpeed::Ep } else { TapeSpeed::Sp }
}

/// 録画できるテープの長さ [秒]。遅く録るほど長く入る
pub fn slot_seconds(speed: TapeSpeed) -> f64 {
    T120 * match speed {
        TapeSpeed::Sp => 1.0,
        TapeSpeed::Lp => 2.0,
        TapeSpeed::Ep => 3.0,
    }
}

pub struct Loaded {
    pub id: String,
    pub reel: Reel,
    pub memory: Memory,
    /// 録画した年と、書き換える前の年
    pub year: i32,
    pub original_year: i32,
    /// 録画の速さと、書き換える前の速さ
    pub speed: TapeSpeed,
    pub original_speed: TapeSpeed,
    pub seed: i32,
    /// つめが折ってある (入れると自動で再生が始まり、録画はできない)
    pub protected: bool,
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Unix 秒 → 西暦
fn year_of(stamp: u64) -> i32 {
    (1970.0 + stamp as f64 / 31_556_952.0) as i32
}

/// ファイルの更新時刻 [Unix 秒]
fn stamp_of(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// 今の時刻 [Unix 秒]
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn this_year() -> i32 {
    year_of(now())
}

/// 録画した年 → 色あせ (0..100)
pub fn fade(year: i32) -> f32 {
    ((this_year() - year) as f32 * 1.3).clamp(0.0, 60.0)
}

fn write_json(file: &Path, value: &impl Serialize) -> std::io::Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(tmp, file)
}

fn read_json<T: serde::de::DeserializeOwned + Default>(file: &Path) -> T {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// 数字の並びを値として比べる (第2話 < 第10話)
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
        let mut n = 0u128;
        while let Some(d) = it.peek().and_then(|c| c.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(d as u128);
            it.next();
        }
        n
    };
    loop {
        let o = match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => number(&mut a).cmp(&number(&mut b)),
            (Some(x), Some(y)) => {
                a.next();
                b.next();
                x.to_lowercase().cmp(y.to_lowercase())
            }
        };
        if o.is_ne() {
            return o;
        }
    }
}

fn hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        if meta.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
            return true;
        }
    }
    let _ = meta;
    name.starts_with('.') || name.starts_with('$')
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// 覚え書きを置く場所。環境変数 `REVHS_HOME` で変えられる
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("REVHS_HOME") {
        return d.into();
    }
    match std::env::var_os(if cfg!(windows) { "APPDATA" } else { "XDG_CONFIG_HOME" }) {
        Some(d) => PathBuf::from(d).join("reVHS"),
        None => home().unwrap_or_default().join(".config").join("revhs"),
    }
}

/// 段ボール箱に届いた YouTube の動画を置く場所
pub fn youtube_dir() -> PathBuf {
    data_dir().join("youtube")
}

/// 取り寄せた動画を残しておく本数。めくらずに棚に並ぶ数 (`revhs/web/src/shelf.ts` の、1 段 28 本が 2 段)
pub const YOUTUBE_LIMIT: usize = 56;

/// 落とされたファイルのうち、テープにするもの (動画らしい最初の 1 つ)
pub fn pick_video(paths: &[PathBuf]) -> Option<&PathBuf> {
    let video = |p: &&PathBuf| p.extension().is_some_and(|x| VIDEO.contains(&x.to_string_lossy().to_lowercase().as_str()));
    paths.iter().find(video).or(paths.first())
}

impl Library {
    pub fn open() -> Self {
        Self::open_at(&data_dir())
    }

    /// 覚え書きを `dir` から読む
    pub fn open_at(dir: &Path) -> Self {
        let file = dir.join("tapes.json");
        let (memory, settings) = (read_json(&file), read_json(&file.with_file_name("settings.json")));
        let mut s = Self { file, memory, tapes: HashMap::new(), dirty: false, settings, busy: HashSet::new() };
        s.remember_demos();
        for (name, ja, en, _, year) in DEMOS {
            let id = format!("demo-{name}");
            let t = Tape { id: id.clone(), origin: Origin::Demo(name), title: [ja.0.into(), en.0.into()], note: [ja.1.into(), en.1.into()], stamp: 0, size: 0, year };
            s.tapes.insert(id, t);
        }
        for n in 1..=SLOTS {
            s.slot(n);
        }
        s
    }

    /// 変わっていれば書き出す
    pub fn save(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let settings = self.file.with_file_name("settings.json");
        if let Err(e) = write_json(&self.file, &self.memory).and_then(|_| write_json(&settings, &self.settings)) {
            eprintln!("{} ({}): {e}", say("巻き位置と設定を保存できません", "Cannot save tape positions and settings"), self.file.display());
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.deck
    }

    pub fn set_settings(&mut self, s: Settings) {
        (self.settings.deck, self.dirty) = (s, true);
    }

    pub fn tv_settings(&self) -> TvSettings {
        self.settings.tv
    }

    pub fn set_tv_settings(&mut self, s: TvSettings) {
        (self.settings.tv, self.dirty) = (s, true);
    }

    pub fn stream(&self) -> Stream {
        self.settings.stream
    }

    pub fn set_stream(&mut self, s: Stream) {
        (self.settings.stream, self.dirty) = (s, true);
    }

    /// 設定と、テープごとに覚えたことを、はじめの状態に戻して書き出す。
    /// 動画は消さない。取り寄せた動画の印と時刻は、古いものから消すのに要るので残す
    pub fn reset(&mut self) {
        self.settings = Saved::default();
        self.memory.retain(|_, m| m.fetched);
        for m in self.memory.values_mut() {
            *m = Memory { fetched: true, used: m.used, seconds: m.seconds, stamp: m.stamp, ..Memory::default() };
        }
        self.remember_demos();
        self.dirty = true;
        self.save();
    }

    /// 最初からあるテープに、はじめの傷みを付ける
    fn remember_demos(&mut self) {
        for (name, _, _, wear, _) in DEMOS {
            self.memory.entry(format!("demo-{name}")).or_insert(Memory { wear, ..Default::default() });
        }
    }

    pub fn update(&mut self, id: &str, f: impl FnOnce(&mut Memory)) {
        f(self.memory.entry(id.to_owned()).or_default());
        self.dirty = true;
    }

    pub fn card(&self, id: &str) -> Option<TapeCard> {
        let t = self.tapes.get(id)?;
        let blank = Memory::default();
        let m = self.memory.get(id).unwrap_or(&blank);
        let known = self.seconds(id);
        let slot = matches!(t.origin, Origin::Slot(_));
        let speed = m.speed.unwrap_or_else(|| if slot { TapeSpeed::Sp } else { usual_speed(known.unwrap_or(0.0)) });
        // 録画できるテープの長さは、録ってあるぶんではなく、カセットに入るぶん
        let seconds = if slot { Some(slot_seconds(speed).max(known.unwrap_or(0.0))) } else { known };
        let mut note = say(&t.note[0], &t.note[1]).clone();
        if slot && let Some(s) = known {
            let s = s.round() as u32;
            note += &format!("  {} {}:{:02}:{:02}", say("録画", "recorded"), s / 3600, s / 60 % 60, s % 60);
        }
        Some(TapeCard {
            id: t.id.clone(),
            title: m.label.clone().unwrap_or_else(|| say(&t.title[0], &t.title[1]).clone()),
            note,
            year: m.year.unwrap_or(t.year),
            speed,
            format: m.format,
            seconds,
            wound: seconds.map_or(0.0, |s| (m.pos / (s * crate::media::FIELD_RATE)).clamp(0.0, 1.0) as f32),
            wear: m.wear,
            plays: m.plays,
            photo: self.path(id).is_some(),
            folder: match &t.origin {
                Origin::File(p) => p.parent().map_or(String::new(), |p| p.to_string_lossy().into_owned()),
                Origin::Demo(_) | Origin::Slot(_) => String::new(),
            },
            size: t.size,
            ordered: matches!(&t.origin, Origin::File(p) if p.parent() == Some(youtube_dir().as_path())),
        })
    }

    /// テープの中身の動画ファイル
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let t = self.tapes.get(id)?;
        match &t.origin {
            Origin::File(p) => Some(p.clone()),
            Origin::Slot(p) => (t.size > 0).then(|| p.clone()),
            Origin::Demo(_) => None,
        }
    }

    /// 録画してある長さ [秒]。空のテープか、まだ調べていなければ None
    pub fn seconds(&self, id: &str) -> Option<f64> {
        let t = self.tapes.get(id)?;
        match &t.origin {
            Origin::Demo(name) => crate::programs::by_name(name).map(|p| p.seconds()),
            Origin::Slot(_) if t.size == 0 => None,
            Origin::File(_) | Origin::Slot(_) => self.memory.get(id).filter(|m| m.stamp == t.stamp)?.seconds,
        }
    }

    // ---- 録画できるテープ ----

    /// 録画を置く場所
    pub fn recordings(&self) -> PathBuf {
        self.file.with_file_name("recordings")
    }

    /// 録画できるテープなら、その動画の場所
    pub fn slot_path(&self, id: &str) -> Option<PathBuf> {
        match &self.tapes.get(id)?.origin {
            Origin::Slot(p) => Some(p.clone()),
            _ => None,
        }
    }

    /// `n` 番のテープを棚に置く
    pub fn slot(&mut self, n: u32) -> String {
        let path = self.recordings().join(format!("tape-{n:02}.mp4"));
        let id = Self::id_of(&path);
        let t = Tape {
            id: id.clone(),
            origin: Origin::Slot(path),
            title: Default::default(),
            note: [format!("録画用テープ {n}"), format!("Blank tape {n}")],
            stamp: 0,
            size: 0,
            year: this_year(),
        };
        self.tapes.insert(id.clone(), t);
        self.look(&id);
        id
    }

    /// 録画できるテープの動画が、あるかを見直す
    pub fn look(&mut self, id: &str) {
        let Some(t) = self.tapes.get_mut(id) else { return };
        let Origin::Slot(path) = &t.origin else { return };
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file());
        t.size = meta.as_ref().map_or(0, |m| m.len());
        t.stamp = meta.as_ref().map_or(0, stamp_of);
        t.year = if t.size > 0 { year_of(t.stamp) } else { this_year() };
    }

    pub fn set_seconds(&mut self, id: &str, seconds: f64) {
        let Some(stamp) = self.tapes.get(id).map(|t| t.stamp) else { return };
        self.update(id, |m| (m.seconds, m.stamp) = (Some(seconds), stamp));
    }

    /// 棚の 1 段を見る。`path` が空なら一番上の棚
    pub fn browse(&mut self, path: &str) -> Shelf {
        if path.is_empty() {
            return self.top();
        }
        let dir = PathBuf::from(path);
        let parent = dir.parent().map_or(String::new(), |p| p.to_string_lossy().into_owned());
        let mut shelf = Shelf {
            path: path.to_owned(),
            name: dir.file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned()),
            parent: Some(parent),
            folders: vec![],
            tapes: vec![],
            error: None,
        };
        if dir == youtube_dir() {
            // 一番上の棚に置いた箱なので、そこへ戻る
            (shelf.name, shelf.parent) = ("YouTube".into(), Some(String::new()));
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                shelf.error = Some(e.to_string());
                return shelf;
            }
        };
        let mut files = Vec::new();
        for e in entries.flatten() {
            // リンクの先を見る
            let Ok(meta) = std::fs::metadata(e.path()) else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if e.metadata().is_ok_and(|m| hidden(&name, &m)) {
                continue;
            }
            if meta.is_dir() {
                shelf.folders.push(Folder { path: e.path().to_string_lossy().into_owned(), name });
            } else if e.path().extension().is_some_and(|x| VIDEO.contains(&x.to_string_lossy().to_lowercase().as_str())) {
                files.push((name, e.path(), meta));
            }
        }
        shelf.folders.sort_by(|a, b| natural(&a.name, &b.name));
        files.sort_by(|a, b| natural(&a.0, &b.0));
        shelf.folders.truncate(LIMIT);
        files.truncate(LIMIT);
        for (_, path, meta) in files {
            let id = self.register(path, &meta);
            shelf.tapes.extend(self.card(&id));
        }
        shelf
    }

    fn register(&mut self, path: PathBuf, meta: &std::fs::Metadata) -> String {
        let id = Self::id_of(&path);
        if self.slot_path(&id).is_some() {
            self.look(&id);
            return id;
        }
        let stamp = stamp_of(meta);
        let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let note = path.extension().unwrap_or_default().to_string_lossy().to_uppercase();
        self.tapes.insert(
            id.clone(),
            Tape { id: id.clone(), origin: Origin::File(path), title: [title.clone(), title], note: [note.clone(), note], stamp, size: meta.len(), year: year_of(stamp) },
        );
        id
    }

    /// 棚を通さずに渡された動画ファイルを、テープにする
    pub fn adopt(&mut self, path: &Path) -> Option<TapeCard> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let id = self.register(path.to_owned(), &meta);
        self.card(&id)
    }

    /// 取り寄せた動画が `limit` 本に収まるまで、最後に見たのが古いものからファイルを消す。
    /// 自分で取り寄せた覚えのあるものだけを数え、`keep` は残す。消したテープを返す
    pub fn expire(&mut self, dir: &Path, limit: usize, keep: &[String]) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
        let mut tapes = Vec::new();
        for e in entries.flatten() {
            // リンクの先は消さない
            let Ok(meta) = e.metadata() else { continue };
            let id = Self::id_of(&e.path());
            if let Some(m) = self.memory.get(&id).filter(|m| m.fetched && meta.is_file()) {
                tapes.push((m.used, id, e.path()));
            }
        }
        tapes.sort();
        let mut left = tapes.len();
        let mut gone = Vec::new();
        for (_, id, path) in tapes {
            if left <= limit {
                break;
            }
            if keep.contains(&id) {
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    left -= 1;
                    self.tapes.remove(&id);
                    gone.push(id);
                }
                Err(e) => eprintln!("{} ({}): {e}", say("古い動画を消せません", "Cannot delete an old video"), path.display()),
            }
        }
        gone
    }

    pub fn id_of(path: &Path) -> String {
        format!("file-{:016x}", fnv(&path.to_string_lossy()))
    }

    /// 一番上の棚: 最初からあるテープと、録画できるテープと、よく使う場所の箱
    fn top(&mut self) -> Shelf {
        let mut tapes: Vec<TapeCard> = DEMOS.iter().filter_map(|d| self.card(&format!("demo-{}", d.0))).collect();
        for n in 1..=SLOTS {
            let id = self.slot(n);
            // 本数を減らしても、録画してあるテープは残す
            if n <= self.settings.deck.blanks || self.path(&id).is_some() {
                tapes.extend(self.card(&id));
            }
        }
        let mut folders = Vec::new();
        let ordered = youtube_dir();
        if ordered.is_dir() {
            folders.push(Folder { path: ordered.to_string_lossy().into_owned(), name: "YouTube".into() });
        }
        if let Some(h) = home() {
            for (dir, name) in [("Videos", "ビデオ"), ("Movies", "ムービー"), ("Desktop", "デスクトップ"), ("Downloads", "ダウンロード")] {
                let p = h.join(dir);
                if p.is_dir() {
                    folders.push(Folder { path: p.to_string_lossy().into_owned(), name: say(name, dir).into() });
                }
            }
            folders.push(Folder { path: h.to_string_lossy().into_owned(), name: say("ホーム", "Home").into() });
        }
        if cfg!(windows) {
            for c in b'A'..=b'Z' {
                let p = format!("{}:\\", c as char);
                if Path::new(&p).is_dir() {
                    folders.push(Folder { path: p, name: say(format!("{}ドライブ", c as char), format!("Drive {}", c as char)) });
                }
            }
        } else {
            folders.push(Folder { path: "/".into(), name: "/".into() });
        }
        Shelf {
            path: String::new(),
            name: say("うちの棚", "Home Shelf").into(),
            parent: None,
            folders,
            tapes,
            error: None,
        }
    }

    /// 必要なら長さを調べてから、デッキに入れる
    pub fn load(library: &std::sync::Mutex<Self>, id: &str) -> Result<Loaded, String> {
        // 録ったものをまとめ終わるまで待つ
        while library.lock().unwrap().busy.contains(id) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (tape, known) = {
            let mut l = library.lock().unwrap();
            l.look(id);
            (l.tapes.get(id).cloned().ok_or_else(|| say("棚にないテープです", "This tape is not on the shelf"))?, l.seconds(id))
        };
        let slot = matches!(tape.origin, Origin::Slot(_));
        let blank = slot && tape.size == 0;
        let seconds = match (known, &tape.origin) {
            (Some(s), _) => s,
            _ if blank => 0.0,
            (None, Origin::File(p) | Origin::Slot(p)) => {
                let s = probe_seconds(p).ok_or_else(|| say("映像を読めないテープです", "This tape has no readable picture"))?;
                library.lock().unwrap().set_seconds(id, s);
                s
            }
            _ => 0.0,
        };
        let memory = library.lock().unwrap().memory.get(id).cloned().unwrap_or_default();
        let original_speed = if slot { TapeSpeed::Sp } else { usual_speed(seconds) };
        let speed = memory.speed.unwrap_or(original_speed);
        let mut reel = match &tape.origin {
            Origin::Demo(name) => crate::programs::by_name(name).map_or_else(|| Reel::blank(T120), Reel::program),
            Origin::Slot(_) if blank => Reel::blank(T120),
            Origin::File(p) | Origin::Slot(p) => Reel::file(p, seconds),
        };
        if slot {
            reel.stretch(slot_seconds(speed));
        }
        let protected = match &tape.origin {
            // 録画の場所にほかの動画が置かれていたら、つめの折れたテープとして扱う
            Origin::Slot(p) => !blank && !crate::record::ours(p),
            _ => true,
        };
        Ok(Loaded {
            id: id.to_owned(),
            reel,
            year: memory.year.unwrap_or(tape.year),
            original_year: tape.year,
            speed,
            original_speed,
            memory,
            seed: (fnv(id) & 0x7FFF_FFFF) as i32,
            protected,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tv::{Fit, TvKind, YcMode};
    use std::cmp::Ordering::*;

    #[test]
    fn numbers_sort_by_value() {
        assert_eq!(natural("第2話", "第10話"), Less);
        assert_eq!(natural("a10", "a9"), Greater);
        assert_eq!(natural("abc", "ABC"), Equal);
        assert_eq!(natural("a", "a1"), Less);
    }

    #[test]
    fn the_first_video_is_picked() {
        let paths = ["memo.txt", "a.MP4", "b.mkv"].map(PathBuf::from);
        assert_eq!(pick_video(&paths), Some(&paths[1]));
        assert_eq!(pick_video(&paths[..1]), Some(&paths[0]));
        assert_eq!(pick_video(&[]), None);
    }

    #[test]
    fn the_least_recently_watched_goes_first() {
        let dir = std::env::temp_dir().join(format!("revhs-expire-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut l = Library::open_at(&dir);
        let mut add = |name: &str, fetched: bool, used: u64| {
            let p = dir.join(name);
            std::fs::write(&p, b"x").unwrap();
            let id = l.adopt(&p).unwrap().id;
            l.update(&id, |m| (m.fetched, m.used) = (fetched, used));
            id
        };
        let (new, old, held, _mine) = (add("a.mp4", true, 30), add("b.mp4", true, 20), add("c.mp4", true, 10), add("d.mp4", false, 0));
        assert!(l.expire(&dir, 3, &[]).is_empty(), "収まっていれば消さない");
        assert_eq!(l.expire(&dir, 2, &[held.clone()]), [old]);
        assert!(!dir.join("b.mp4").exists() && dir.join("c.mp4").exists());
        assert_eq!(l.expire(&dir, 0, &[held]), [new]);
        assert!(dir.join("c.mp4").exists() && dir.join("d.mp4").exists(), "手元のものと、自分で置いたものは残す");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_becomes_a_shelf() {
        let dir = std::env::temp_dir().join(format!("revhs-shelf-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("中の箱")).unwrap();
        for f in ["第10話.MP4", "第2話.mkv", "memo.txt", ".hidden.mp4"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let mut l = Library::open_at(&dir);
        let s = l.browse(&dir.to_string_lossy());
        assert_eq!(s.folders.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["中の箱"]);
        assert_eq!(s.tapes.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["第2話", "第10話"]);
        assert_eq!(s.parent.as_deref(), Some(&*dir.parent().unwrap().to_string_lossy()));
        // 書き直したラベルと巻き位置は、ファイルに触れずに残る
        let id = s.tapes[0].id.clone();
        l.update(&id, |m| (m.label, m.pos, m.year) = (Some("最終回".into()), 600.0, Some(1988)));
        l.set_settings(Settings { color: 3, ..Settings::default() });
        l.set_seconds(&id, 100.0);
        l.save();
        let card = l.browse(&dir.to_string_lossy()).tapes[0].clone();
        assert_eq!((card.title.as_str(), card.seconds), ("最終回", Some(100.0)));
        assert!((card.wound - 0.1).abs() < 0.01);
        assert_eq!(card.year, 1988);
        // 録画の速さは、書き換えるまでは長さで決まる
        assert_eq!(card.speed, TapeSpeed::Sp);
        l.set_seconds(&id, 7600.0);
        assert_eq!(l.card(&id).unwrap().speed, TapeSpeed::Ep);
        l.update(&id, |m| (m.speed, m.format) = (Some(TapeSpeed::Lp), Format::Svhs));
        l.save();
        assert_eq!(l.card(&id).unwrap().speed, TapeSpeed::Lp);
        let again = Library::open_at(&dir);
        assert_eq!((again.memory[&id].year, again.settings().color), (Some(1988), 3));
        assert_eq!(again.memory[&id].speed, Some(TapeSpeed::Lp));
        assert_eq!((card.format, again.memory[&id].format), (Format::Vhs, Format::Svhs));
        assert_eq!(std::fs::read(dir.join("第2話.mkv")).unwrap(), b"x");
        assert!(dir.join("tapes.json").is_file());
        // すべて戻しても、ファイルは残る
        l.set_tv_settings(TvSettings { overscan: -4, kind: TvKind::Wide, yc: YcMode::Two, fit: Fit::Zoom });
        l.update("demo-cg", |m| (m.plays, m.wear) = (3, 80.0));
        l.update(&s.tapes[1].id, |m| (m.fetched, m.used, m.plays) = (true, 7, 2));
        l.save();
        assert_eq!(Library::open_at(&dir).tv_settings(), TvSettings { overscan: -4, kind: TvKind::Wide, yc: YcMode::Two, fit: Fit::Zoom });
        l.reset();
        let clean = Library::open_at(&dir);
        assert_eq!((clean.settings(), clean.tv_settings()), (Settings::default(), TvSettings::default()));
        assert!(!clean.memory.contains_key(&id));
        assert_eq!((clean.memory["demo-cg"].plays, clean.memory["demo-cg"].wear), (0, 34.0));
        let kept = &clean.memory[&s.tapes[1].id];
        assert_eq!((kept.fetched, kept.used, kept.plays), (true, 7, 0));
        assert!(dir.join("第2話.mkv").exists());
        // 前の版の settings.json も読める
        std::fs::write(dir.join("settings.json"), r#"{"color":2,"auto_tracking":false}"#).unwrap();
        let old = Library::open_at(&dir);
        assert_eq!((old.settings().color, old.settings().auto_play, old.settings().blanks, old.tv_settings()), (2, true, 5, TvSettings::default()));
        assert!(l.browse(&dir.join("ない").to_string_lossy()).error.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
