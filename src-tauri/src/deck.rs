//! 動画ファイルの特殊再生 (早送り・巻き戻し・スチル)。
//!
//! テープの走行とヘッドの軌跡は [`rarvs_tape::deck`](rarvs_ntsc::tape::deck) が計算する。ここでは、
//! 動画の 1 フィールドを 1 本のトラックとみなして必要なところを先読みし、1 走査で読める行を並べた画像を作る。
//! 通常再生に戻るときは、走行が落ち着いてから普段の連続した読み出し ([`FrameStream`]) に引き継ぐ。

use crate::ffmpeg::{FrameStream, StreamFrame, StreamSpec, VideoFormat, command, ffmpeg_path, probe_hdr, read_frame, scale_filter};
use rarvs_hdr::{HdrConfig, HdrConverter, HdrFormat};
use rarvs_ntsc::params::SourceFit;
use rarvs_ntsc::tape::TapeScan;
use rarvs_ntsc::tape::deck::{Deck, RowSource, TapeMode};
use rarvs_ntsc::{Params, RgbFrame, Standard};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 1 回の ffmpeg で読むフレーム数
const CHUNK: i64 = 64;
/// サーチ中に並べて読む数 (起動とシークの待ちを隠す)
const PARALLEL: i64 = 5;
/// 通常再生へ戻るとき、連続した読み出しを何秒先から始めるか
const HANDOFF_LEAD_S: f64 = 0.8;
/// 音声の読み出しを何秒先から始めるか
const AUDIO_LEAD_S: f64 = 0.35;

/// 特殊再生が使える設定か (VHS のアナログ記録の経路だけ。動画ファイルかどうかは別に見る)
pub fn available(p: &Params) -> bool {
    p.deck.enabled
        && p.encoder.enabled
        && p.tape.enabled
        && !p.tape.format.is_digital()
        && !(p.hd() || p.ld.enabled || p.dvd.enabled || p.vcd.enabled)
}

/// 読んだフレーム (トラック番号 = フィールド番号で引く)
#[derive(Default)]
struct Cache {
    frames: Mutex<BTreeMap<i64, Arc<RgbFrame>>>,
    arrived: Condvar,
}

impl Cache {
    /// `track` に最も近いフレームと、そのずれ
    fn nearest(frames: &BTreeMap<i64, Arc<RgbFrame>>, track: i64) -> Option<(i64, &Arc<RgbFrame>)> {
        let below = frames.range(..=track).next_back();
        let above = frames.range(track..).next();
        below.into_iter().chain(above).map(|(k, f)| ((k - track).abs(), f)).min_by_key(|(d, _)| *d)
    }

    fn get(&self, track: i64, tolerance: i64, deadline: Instant) -> Option<Arc<RgbFrame>> {
        let mut frames = self.frames.lock().unwrap();
        loop {
            let near = Self::nearest(&frames, track);
            let left = deadline.saturating_duration_since(Instant::now());
            if near.is_some_and(|(d, _)| d <= tolerance) || left.is_zero() {
                return near.map(|(_, f)| f.clone());
            }
            frames = self.arrived.wait_timeout(frames, left).unwrap().0;
        }
    }
}

/// 読み込み中 (または読み終えた) 区間。捨てると ffmpeg を止める
struct Job {
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        // 起動中で鍵が取れなければ、読み手が起動の後に取り消しを見て止める (再生を待たせない)
        if let Ok(mut c) = self.child.try_lock() && let Some(c) = c.as_mut() {
            let _ = c.kill();
        }
    }
}

/// 動画のどこをどう読むか
#[derive(Clone)]
struct Media {
    path: PathBuf,
    fit: SourceFit,
    fmt: VideoFormat,
    /// HDR なら形式 (最初に読むときに調べる)
    hdr: Arc<OnceLock<Option<HdrFormat>>>,
}

impl Media {
    fn rate(&self) -> f64 {
        self.fmt.rate.0 as f64 / self.fmt.rate.1 as f64
    }

    /// トラック `first` から `step` おきに [`CHUNK`] 枚読む
    fn load(&self, first: i64, step: i64, cache: &Cache, cancel: &AtomicBool, slot: &Mutex<Option<Child>>) {
        let hdr = *self.hdr.get_or_init(|| probe_hdr(&self.path));
        let start = first as f64 / self.rate();
        // 開始時刻に映っているフレームはその前から始まっているので、少し手前から復号する
        let pre = start.min(0.2);
        let (w, h) = self.fmt.size;
        let mut cmd = command(&ffmpeg_path());
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss", &format!("{:.6}", start - pre), "-i"])
            .arg(&self.path)
            .args(["-an", "-sn", "-vf"])
            .arg(format!(
                "fps=fps={}/{}:start_time={pre:.6},{}",
                self.fmt.rate.0,
                self.fmt.rate.1 as i64 * step,
                scale_filter(self.fit, self.fmt.size, self.fmt.aspect, Default::default())
            ))
            .args(["-frames:v", &CHUNK.to_string(), "-pix_fmt"])
            .arg(if hdr.is_some() { HdrFormat::FFMPEG_PIX_FMT } else { "rgb24" })
            .args(["-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut stdout = {
            let mut slot = slot.lock().unwrap();
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let Ok(mut child) = cmd.spawn() else { return };
            let out = child.stdout.take().unwrap();
            *slot = Some(child);
            out
        };
        if cancel.load(Ordering::Acquire) && let Some(c) = slot.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
        let converter = hdr.map(|f| HdrConverter::new(f, HdrConfig::default()));
        for i in 0..CHUNK {
            let mut buf = vec![0u8; w * h * if converter.is_some() { 6 } else { 3 }];
            if !matches!(read_frame(&mut stdout, &mut buf), Ok(true)) {
                break;
            }
            let frame = match &converter {
                Some(c) => StreamFrame::Linear(c.convert_rgb48le(w, h, &buf).unwrap()).into_rgb(),
                None => RgbFrame::from_raw(w, h, buf).unwrap(),
            };
            let mut frames = cache.frames.lock().unwrap();
            // 取り消しは鍵を取ってから見る (捨てた範囲にフレームを戻さない)
            if cancel.load(Ordering::Acquire) {
                break;
            }
            frames.insert(first + i * step, Arc::new(frame));
            cache.arrived.notify_all();
        }
        let child = slot.lock().unwrap().take();
        if let Some(mut c) = child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// 通常再生への引き継ぎ
pub enum Handoff {
    None,
    /// 音声をこの位置 [秒] から読み始める (まだ鳴らさない)
    PrepareAudio(f64),
    /// 音声を鳴らす
    Unmute,
    /// 連続した読み出しに切り替える (位置 [秒])
    Stream(f64, Box<FrameStream>),
}

struct Resume {
    /// 音声を鳴らし始める位置 [秒] (鳴らしたら None)
    audio_at: Option<f64>,
    stream: Option<(f64, Receiver<Result<FrameStream, String>>)>,
    lead: f64,
}

/// 特殊再生中の動画ファイル
pub struct DeckRun {
    deck: Deck,
    media: Media,
    duration: f64,
    cache: Arc<Cache>,
    /// (間引き, 区間の番号) → 読み込み
    jobs: HashMap<(i64, i64), Job>,
    resume: Option<Resume>,
    frame: RgbFrame,
}

impl DeckRun {
    /// `position` 秒から始める。`shown` は今出している画像 (最初のフレームが読めるまで使う)
    pub fn new(spec: &StreamSpec, fmt: VideoFormat, duration: f64, position: f64, playing: bool, shown: Option<RgbFrame>) -> Option<Self> {
        let StreamSpec::File { path, looped: false, fit, .. } = spec else { return None };
        let media = Media { path: path.clone(), fit: *fit, fmt, hdr: Default::default() };
        let pos = position * media.rate();
        let cache = Arc::new(Cache::default());
        if let Some(f) = shown.filter(|f| (f.width, f.height) == fmt.size) {
            cache.frames.lock().unwrap().insert(pos.round() as i64, Arc::new(f));
        }
        Some(Self {
            deck: Deck::new(pos, playing),
            media,
            duration,
            cache,
            jobs: HashMap::new(),
            resume: None,
            frame: RgbFrame::new(fmt.size.0, fmt.size.1),
        })
    }

    pub fn mode(&self) -> TapeMode {
        self.deck.mode()
    }

    pub fn set_mode(&mut self, mode: TapeMode) {
        self.deck.set_mode(mode);
        if mode != TapeMode::Play {
            self.resume = None;
        }
    }

    /// テープの位置 [秒]
    pub fn position(&self) -> f64 {
        (self.deck.position() / self.media.rate()).clamp(0.0, self.duration)
    }

    pub fn seek(&mut self, t: f64) {
        self.deck.seek(t * self.media.rate());
        self.resume = None;
    }

    /// 通常再生のまま終わりに着いた
    pub fn ended(&self) -> bool {
        self.mode() == TapeMode::Play && self.deck.position() >= self.end()
    }

    /// 配置やテレビ方式が変わった: 位置と動作はそのまま、フレームを読み直す
    pub fn retarget(&mut self, spec: &StreamSpec, fmt: VideoFormat) {
        let StreamSpec::File { fit, .. } = spec else { return };
        if (*fit, fmt) == (self.media.fit, self.media.fmt) {
            return;
        }
        let t = self.position();
        self.media.fit = *fit;
        self.media.fmt = fmt;
        self.jobs.clear();
        self.cache = Arc::new(Cache::default());
        self.frame = RgbFrame::new(fmt.size.0, fmt.size.1);
        self.seek(t);
    }

    /// 今の位置の 1 フレーム (特殊再生をやめて絵だけ止めるとき)
    pub fn still_frame(&self) -> RgbFrame {
        let near = self.cache.get(self.deck.position() as i64, i64::MAX, Instant::now());
        near.map_or_else(|| self.frame.clone(), |f| (*f).clone())
    }

    /// 最後のトラック
    fn end(&self) -> f64 {
        (self.duration * self.media.rate() - 2.0).max(0.0)
    }

    /// 1 フィールドぶん走らせ、読めた行を並べた画像、走査の状態、走査の始めに読んだフレームの番号を返す
    pub fn field(&mut self, p: &Params, s: &Standard, parity: u8) -> (&RgbFrame, TapeScan, u64) {
        self.request(p);
        let scan = self.deck.step(&p.deck, s, parity, p.transport.head_switch_lines, p.seed);
        // テープの端では止まる
        let (pos, end) = (self.deck.position(), self.end());
        match self.mode() {
            TapeMode::Cue if pos >= end => {
                self.deck = Deck::new(end, false);
                self.deck.set_mode(TapeMode::Still);
            }
            TapeMode::Review if pos <= 0.0 => {
                self.deck = Deck::new(0.0, false);
                self.deck.set_mode(TapeMode::Still);
            }
            _ => {}
        }
        // 読み込みが間に合わないときは近いフレームで代え、離れすぎたら少しだけ待つ (テープが遅くなる)
        let tolerance = 64 + 8 * self.deck.velocity().abs() as i64;
        let deadline = Instant::now() + Duration::from_millis(80);
        let mut read: HashMap<i64, Option<Arc<RgbFrame>>> = HashMap::new();
        for r in scan.rows.iter().flatten() {
            let track = r.track.clamp(0, end as i64 + 1);
            read.entry(r.track).or_insert_with(|| self.cache.get(track, tolerance, deadline));
        }
        compose(&scan.rows, |t| read.get(&t).and_then(|f| f.as_deref()), parity, &mut self.frame);
        let first = scan.rows.iter().flatten().next().map_or(0, |r| r.track.max(0) as u64 / 2);
        (&self.frame, scan.tape, first)
    }

    /// 進む先を読み始め、通り過ぎたぶんを捨てる
    fn request(&mut self, p: &Params) {
        // 動作を切り替えた直後は惰性で前の向きに走っているので、向きは実際の速さで決める
        let (v, search) = (self.deck.velocity(), matches!(self.mode(), TapeMode::Cue | TapeMode::Review));
        let moving = v.abs() > 1.5;
        let dir = if moving && v < 0.0 || !moving && self.mode() == TapeMode::Review { -1 } else { 1 };
        let (step, count) = match () {
            _ if !search && !moving => (1, 2),
            _ if p.deck.search_speed > 12.0 => (4, PARALLEL),
            _ => (2, if search { PARALLEL } else { 2 }),
        };
        let span = CHUNK * step;
        let here = (self.deck.position() as i64).div_euclid(span);
        let last = (self.end() as i64).div_euclid(span);
        let wanted: Vec<i64> = (0..count).map(|i| here + dir * i).filter(|i| (0..=last).contains(i)).collect();
        // 行のずれと惰性で少し戻ることがあるので、後ろも 1 区間は残す
        let (lo, hi) = (here.min(here + dir * (count - 1)) - 1, here.max(here + dir * (count - 1)) + 1);
        let before = self.jobs.len();
        self.jobs.retain(|(s, i), _| *s == step && (lo..=hi).contains(i));
        let dropped = self.jobs.len() != before;
        if dropped || wanted.iter().any(|i| !self.jobs.contains_key(&(step, *i))) {
            self.cache.frames.lock().unwrap().retain(|k, _| (lo * span..(hi + 1) * span).contains(k));
        }
        for i in wanted {
            self.jobs.entry((step, i)).or_insert_with(|| {
                let job = Job { cancel: Default::default(), child: Default::default() };
                let (media, cache) = (self.media.clone(), self.cache.clone());
                let (cancel, child) = (job.cancel.clone(), job.child.clone());
                std::thread::spawn(move || media.load(i * span, step, &cache, &cancel, &child));
                job
            });
        }
    }

    /// 通常再生に戻る途中の引き継ぎを進める (1 フィールドに 1 回)
    pub fn handoff(&mut self) -> Handoff {
        if !self.deck.locked() {
            return Handoff::None;
        }
        let now = self.position();
        let rate = self.media.rate();
        let Some(r) = &mut self.resume else {
            let at = now + AUDIO_LEAD_S;
            self.resume = Some(Resume { audio_at: Some(at), stream: None, lead: HANDOFF_LEAD_S });
            return Handoff::PrepareAudio(at);
        };
        if r.audio_at.is_some_and(|t| now >= t) {
            r.audio_at = None;
            return Handoff::Unmute;
        }
        match r.stream.take() {
            None => {
                let at = ((now + r.lead) * rate).ceil() / rate;
                // 終わりの間際では引き継がず、そのまま最後まで走らせる
                if at < self.duration - 0.3 {
                    let spec = StreamSpec::File {
                        path: self.media.path.clone(),
                        looped: false,
                        realtime: true,
                        start: at,
                        fit: self.media.fit,
                    };
                    let (fmt, (tx, rx)) = (self.media.fmt, channel());
                    std::thread::spawn(move || {
                        let _ = tx.send(FrameStream::open(&spec, true, fmt).and_then(|mut s| s.wait_first().map(|_| s)));
                    });
                    r.stream = Some((at, rx));
                }
            }
            Some((at, rx)) if now + 0.5 / rate >= at => match rx.try_recv() {
                Ok(Ok(s)) if now - at < 2.5 / rate => return Handoff::Stream(at, Box::new(s)),
                // 間に合わなかった: もっと先から開き直す
                Ok(_) | Err(TryRecvError::Disconnected) => r.lead = (r.lead * 2.0).min(6.0),
                Err(TryRecvError::Empty) => r.stream = Some((at, rx)),
            },
            waiting => r.stream = waiting,
        }
        Handoff::None
    }
}

/// 読めた行を並べて 1 枚の画像にする。`parity` のフィールドの行に読んだ行を、対の行に元の隣の行を置く
fn compose<'a>(rows: &[Option<RowSource>], frame: impl Fn(i64) -> Option<&'a RgbFrame>, parity: u8, out: &mut RgbFrame) {
    let (stride, h, o) = (out.width * 3, out.height, parity as usize & 1);
    for (j, r) in rows.iter().enumerate().take(h / 2) {
        let src = r.and_then(|r| {
            let row = 2 * usize::try_from(r.row).ok()?;
            (row + 1 < h).then_some((frame(r.track)?, row, r.track.rem_euclid(2) as usize))
        });
        for (y, own) in [(2 * j + o, true), (2 * j + 1 - o, false)] {
            let dst = &mut out.data[y * stride..(y + 1) * stride];
            match src {
                Some((f, row, tp)) => {
                    let y = row + if own { tp } else { 1 - tp };
                    dst.copy_from_slice(&f.data[y * stride..(y + 1) * stride]);
                }
                None => dst.fill(0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 読んだ行は、録画したフィールドの行から取り出して今のフィールドの行に置く
    #[test]
    fn compose_moves_rows_between_fields() {
        let mut src = RgbFrame::new(2, 8);
        for y in 0..8 {
            src.data[y * 6..(y + 1) * 6].fill(10 + y as u8);
        }
        let mut out = RgbFrame::new(2, 8);
        let rows = [Some(RowSource { track: 5, row: 1 }), None, Some(RowSource { track: 5, row: -1 }), Some(RowSource { track: 5, row: 3 })];
        compose(&rows, |t| (t == 5).then_some(&src), 0, &mut out);
        let col: Vec<u8> = (0..8).map(|y| out.data[y * 6]).collect();
        // 第 1 フィールド (偶数行) に、第 2 フィールドの行 (奇数行) が入る
        assert_eq!(col, [13, 12, 0, 0, 0, 0, 17, 16]);
    }

    #[test]
    fn nearest_frame_wins() {
        let c = Cache::default();
        assert!(c.get(3, 1, Instant::now()).is_none());
        for (k, v) in [(0, 1u8), (10, 2)] {
            let mut f = RgbFrame::new(1, 1);
            f.data.fill(v);
            c.frames.lock().unwrap().insert(k, Arc::new(f));
        }
        assert_eq!(c.get(4, 0, Instant::now()).unwrap().data[0], 1);
        assert_eq!(c.get(6, 0, Instant::now()).unwrap().data[0], 2);
        assert_eq!(c.get(99, 0, Instant::now()).unwrap().data[0], 2);
    }

    /// 特殊再生は VHS のアナログ記録の経路だけ
    #[test]
    fn needs_the_analog_tape_path() {
        let mut p = Params::default();
        p.tape.enabled = true;
        p.encoder.enabled = true;
        assert!(available(&p));
        p.vcd.enabled = true;
        assert!(!available(&p));
        p.vcd.enabled = false;
        p.deck.enabled = false;
        assert!(!available(&p));
    }
}
