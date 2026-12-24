//! テープに録画されている中身。
//!
//! 1 トラック = 1 フィールドとして、走査で読めた行 ([`LineSource`]) から画像を組み立てる。
//! 動画ファイルは [`CHUNK`] トラックずつ ffmpeg で JPEG と PCM にして持ち、進む向きに先読みする。
//! 圧縮したまま持つので、早送りで並べて読んでもメモリをほとんど使わない。

use crate::programs::Program;
use rarvs_ntsc::RgbFrame;
use rarvs_tape::deck::LineSource;
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const WIDTH: usize = 754;
pub const HEIGHT: usize = 480;
/// フィールド周波数 (NTSC)
pub const FIELD_RATE: f64 = 60_000.0 / 1001.0;
pub const SAMPLE_RATE: f64 = 48_000.0;
/// 1 区間のトラック数。4.004 秒で、音声もちょうど整数サンプル (800.8 × 240) になる
const CHUNK: i64 = 240;
const CHUNK_SAMPLES: usize = 192_192;
/// 復号済みの画像を残す枚数
const DECODED: usize = 48;
/// 番組の後ろに残る、何も録画されていない部分 [トラック]
const LEADER: i64 = 720;
const STRIDE: usize = WIDTH * 3;

/// トラック番号 → 音声のサンプル番号
pub fn sample_at(track: f64) -> i64 {
    (track * SAMPLE_RATE / FIELD_RATE).round() as i64
}

enum Content {
    Program(Box<dyn Program>),
    File(FileReel),
    Blank,
}

pub struct Reel {
    content: Content,
    /// 録画されているトラック数
    recorded: i64,
    /// テープの終わり [トラック]
    end: i64,
}

impl Reel {
    pub fn program(p: Box<dyn Program>) -> Self {
        let recorded = (p.seconds() * FIELD_RATE) as i64;
        Self { content: Content::Program(p), recorded, end: recorded + LEADER }
    }

    pub fn file(path: &Path, seconds: f64) -> Self {
        let recorded = ((seconds * FIELD_RATE) as i64).max(2);
        Self { content: Content::File(FileReel::new(path.to_owned(), recorded)), recorded, end: recorded + LEADER }
    }

    pub fn blank(seconds: f64) -> Self {
        Self { content: Content::Blank, recorded: 0, end: (seconds * FIELD_RATE) as i64 }
    }

    /// テープの長さを `seconds` にする。録画より短くはしない
    pub fn stretch(&mut self, seconds: f64) {
        self.end = ((seconds * FIELD_RATE) as i64).max(self.recorded + LEADER);
    }

    /// 中身を手放して、長さだけを残す。重ねて録るときに使う
    pub fn erase(&mut self) {
        (self.content, self.recorded) = (Content::Blank, 0);
    }

    /// 録画の終わり [トラック]
    pub fn recorded_end(&self) -> i64 {
        self.recorded
    }

    pub fn end(&self) -> f64 {
        self.end as f64
    }

    pub fn recorded_tracks(&self) -> i64 {
        self.recorded.max(1)
    }

    /// `track` に何か録画されているか
    pub fn recorded(&self, track: f64) -> bool {
        track < self.recorded as f64
    }

    /// 進む先を読み始める
    pub fn request(&mut self, pos: f64, velocity: f64) {
        if let Content::File(f) = &mut self.content {
            f.request(pos, velocity);
        }
    }

    /// `pos` から再生を始められるだけ読めているか
    pub fn ready(&self, pos: f64) -> bool {
        match &self.content {
            Content::File(f) => !self.recorded(pos) || f.ready(pos as i64),
            _ => true,
        }
    }

    /// `pos` から先に、途切れずに読めている長さ [秒]。先読みの要らないテープなら None
    pub fn ahead(&self, pos: f64) -> Option<f64> {
        match &self.content {
            Content::File(f) if self.recorded(pos) => Some(f.ahead(pos as i64) as f64 / FIELD_RATE),
            _ => None,
        }
    }

    /// 走査で読めた行を並べる。まだ読めていない行は、前の画像のまま残す
    pub fn compose(&mut self, lines: &[Option<LineSource>], out: &mut RgbFrame) {
        let last = (self.recorded - 1).max(0);
        let rows = out.data.par_chunks_exact_mut(STRIDE).zip(lines);
        match &mut self.content {
            Content::Blank => out.data.fill(0),
            Content::Program(p) => {
                let mut painters = HashMap::new();
                for l in lines.iter().flatten() {
                    painters.entry(l.track).or_insert_with(|| p.painter(l.track.clamp(0, last)));
                }
                rows.for_each(|(dst, l)| match l {
                    Some(l) => painters[&l.track](l.line, dst),
                    None => dst.fill(0),
                });
            }
            Content::File(f) => {
                let mut tracks: Vec<i64> = lines.iter().flatten().map(|l| l.track).collect();
                tracks.sort_unstable();
                tracks.dedup();
                let frames: HashMap<i64, Option<Arc<RgbFrame>>> =
                    tracks.par_iter().map(|t| (*t, f.frame((*t).clamp(0, last)))).collect();
                f.trim();
                rows.for_each(|(dst, l)| match l {
                    Some(l) => {
                        if let Some(Some(src)) = frames.get(&l.track) {
                            dst.copy_from_slice(&src.data[l.line * STRIDE..(l.line + 1) * STRIDE]);
                        }
                    }
                    None => dst.fill(0),
                });
            }
        }
    }

    /// 48 kHz ステレオの音声を `start` サンプル目から `out` (インターリーブ) に書く
    pub fn audio(&self, start: i64, out: &mut [f32]) {
        out.fill(0.0);
        match &self.content {
            Content::Blank => {}
            Content::Program(p) => {
                let end = sample_at(self.recorded as f64);
                for (i, o) in out.chunks_exact_mut(2).enumerate() {
                    let n = start + i as i64;
                    if (0..end).contains(&n) {
                        o.copy_from_slice(&p.sample(n as f64 / SAMPLE_RATE));
                    }
                }
            }
            Content::File(f) => f.audio(start, out),
        }
    }
}

// ---- 動画ファイル ----

#[derive(Default)]
struct Chunk {
    frames: Mutex<Vec<Arc<[u8]>>>,
    audio: Mutex<Vec<i16>>,
    cancel: AtomicBool,
    finished: AtomicBool,
    audio_finished: AtomicBool,
    children: Mutex<Vec<Child>>,
}

impl Chunk {
    /// 子プロセスを登録する。もう要らなくなっていたら始めない
    fn adopt(&self, mut child: Child) -> bool {
        let mut children = self.children.lock().unwrap();
        if self.cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        children.push(child);
        true
    }

    fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
        for mut c in self.children.lock().unwrap().drain(..) {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

struct FileReel {
    path: PathBuf,
    recorded: i64,
    chunks: HashMap<i64, Arc<Chunk>>,
    decoded: Mutex<HashMap<i64, (u64, Arc<RgbFrame>)>>,
    clock: std::sync::atomic::AtomicU64,
}

impl Drop for FileReel {
    fn drop(&mut self) {
        self.chunks.values().for_each(|c| c.stop());
    }
}

impl FileReel {
    fn new(path: PathBuf, recorded: i64) -> Self {
        Self { path, recorded, chunks: HashMap::new(), decoded: Default::default(), clock: Default::default() }
    }

    fn request(&mut self, pos: f64, velocity: f64) {
        let here = (pos as i64).div_euclid(CHUNK);
        let last = (self.recorded - 1).div_euclid(CHUNK);
        let (dir, ahead) = if velocity.abs() > 1.5 { (velocity.signum() as i64, 5) } else { (1, 2) };
        let wanted: Vec<i64> = (0..=ahead).map(|i| here + dir * i).filter(|i| (0..=last).contains(i)).collect();
        let (lo, hi) = (here.min(here + dir * ahead) - 1, here.max(here + dir * ahead) + 1);
        self.chunks.retain(|i, c| {
            let keep = (lo..=hi).contains(i);
            if !keep {
                c.stop();
            }
            keep
        });
        for i in wanted {
            self.chunks.entry(i).or_insert_with(|| {
                let chunk = Arc::new(Chunk::default());
                let (path, c) = (self.path.clone(), chunk.clone());
                std::thread::spawn(move || {
                    load_video(&path, i, &c);
                    c.finished.store(true, Ordering::Release);
                });
                let (path, c) = (self.path.clone(), chunk.clone());
                std::thread::spawn(move || {
                    load_audio(&path, i, &c);
                    c.audio_finished.store(true, Ordering::Release);
                });
                chunk
            });
        }
    }

    fn ready(&self, track: i64) -> bool {
        let Some(c) = self.chunks.get(&track.div_euclid(CHUNK)) else { return false };
        let need = (track.rem_euclid(CHUNK) as usize + 20).min(CHUNK as usize);
        (c.finished.load(Ordering::Acquire) || c.frames.lock().unwrap().len() >= need) && c.audio_finished.load(Ordering::Acquire)
    }

    fn ahead(&self, track: i64) -> i64 {
        let mut at = track;
        while let Some(c) = self.chunks.get(&at.div_euclid(CHUNK)) {
            let start = at.div_euclid(CHUNK) * CHUNK;
            let read = c.frames.lock().unwrap().len() as i64;
            at = at.max(start + read);
            if read < CHUNK {
                break;
            }
        }
        at - track
    }

    fn frame(&self, track: i64) -> Option<Arc<RgbFrame>> {
        let chunk = self.chunks.get(&track.div_euclid(CHUNK))?;
        let (jpeg, index) = {
            let frames = chunk.frames.lock().unwrap();
            // 端のフレームが足りないときや、まだ届いていないときは、一番近いもので代える
            let i = (track.rem_euclid(CHUNK) as usize).min(frames.len().checked_sub(1)?);
            (frames[i].clone(), track.div_euclid(CHUNK) * CHUNK + i as i64)
        };
        let now = self.clock.fetch_add(1, Ordering::Relaxed);
        if let Some(e) = self.decoded.lock().unwrap().get_mut(&index) {
            e.0 = now;
            return Some(e.1.clone());
        }
        let img = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).ok()?.into_rgb8();
        let frame = Arc::new(RgbFrame::from_raw(WIDTH, HEIGHT, img.into_raw())?);
        self.decoded.lock().unwrap().insert(index, (now, frame.clone()));
        Some(frame)
    }

    /// 使っていない復号済みの画像を捨てる
    fn trim(&self) {
        let mut d = self.decoded.lock().unwrap();
        if d.len() > DECODED {
            let mut ages: Vec<u64> = d.values().map(|e| e.0).collect();
            ages.sort_unstable();
            let oldest = ages[ages.len() - DECODED];
            d.retain(|_, e| e.0 >= oldest);
        }
    }

    fn audio(&self, start: i64, out: &mut [f32]) {
        let n = CHUNK_SAMPLES as i64;
        for (i, o) in out.chunks_exact_mut(2).enumerate() {
            let at = start + i as i64;
            let Some(c) = self.chunks.get(&at.div_euclid(n)) else { continue };
            let k = at.rem_euclid(n) as usize * 2;
            // 1 サンプルごとの鍵でも競合はないので、遅くはならない
            if let Some(s) = c.audio.lock().unwrap().get(k..k + 2) {
                (o[0], o[1]) = (s[0] as f32 / 32768.0, s[1] as f32 / 32768.0);
            }
        }
    }
}

/// 4:3 の画面 (画素は正方でない) に、縦横比を保って収める ffmpeg のフィルタ
pub fn fit_filter() -> String {
    format!(
        "scale=w='if(gte(dar,4/3),{WIDTH},trunc({WIDTH}*dar*3/8)*2)':h='if(gte(dar,4/3),trunc({HEIGHT}*4/3/dar/2)*2,{HEIGHT})':flags=area+accurate_rnd:out_range=pc,\
         pad={WIDTH}:{HEIGHT}:(ow-iw)/2:(oh-ih)/2"
    )
}

fn load_video(path: &Path, index: i64, chunk: &Chunk) {
    let start = (index * CHUNK) as f64 / FIELD_RATE;
    // 開始時刻に映っているフレームはその前から始まっているので、少し手前から復号する
    let pre = start.min(0.2);
    let vf = format!("fps=fps=60000/1001:start_time={pre:.6},{},setsar=1,setpts=PTS-STARTPTS", fit_filter());
    // 最後の setpts がないと、捨てた先頭ぶんのすき間を ffmpeg が同じ絵で埋めて、映像が遅れる
    let mut cmd = background(tool("ffmpeg"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-threads", "2"])
        .args(["-ss", &format!("{:.6}", start - pre), "-i"])
        .arg(path)
        // ffmpeg 7.1 は、setpts のあとの速さを 25 枚と取り違える
        .args(["-an", "-sn", "-dn", "-vf", &vf, "-r", "60000/1001", "-frames:v", &CHUNK.to_string()])
        .args(["-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-q:v", "3", "-f", "mjpeg", "-"]);
    let Some(mut out) = spawn(cmd, chunk) else { return };
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 20);
    let mut block = vec![0u8; 1 << 16];
    let mut scanned = 0;
    while let Ok(n) = out.read(&mut block) {
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&block[..n]);
        // 画像データの中の FF は FF 00 になるので、FF D9 が 1 枚の終わり
        while let Some(i) = buf[scanned..].windows(2).position(|w| w == [0xFF, 0xD9]) {
            let end = scanned + i + 2;
            let jpeg: Arc<[u8]> = buf[..end].into();
            buf.drain(..end);
            scanned = 0;
            chunk.frames.lock().unwrap().push(jpeg);
        }
        scanned = buf.len().saturating_sub(1);
    }
}

fn load_audio(path: &Path, index: i64, chunk: &Chunk) {
    let start = (index * CHUNK) as f64 / FIELD_RATE;
    // 圧縮音声は前のパケットがないと頭が欠けるので、手前から復号して捨てる
    let pre = if index > 0 { 0.1 } else { 0.0 };
    let skip = (pre * SAMPLE_RATE) as usize * 4;
    let mut cmd = background(tool("ffmpeg"));
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-threads", "1"])
        .args(["-ss", &format!("{:.6}", start - pre), "-i"])
        .arg(path)
        .args(["-vn", "-sn", "-dn", "-af", "aresample=48000:first_pts=0", "-t", &format!("{:.6}", CHUNK_SAMPLES as f64 / SAMPLE_RATE + pre)])
        .args(["-ac", "2", "-ar", "48000", "-f", "s16le", "-"]);
    let Some(mut out) = spawn(cmd, chunk) else { return };
    let mut pcm = Vec::new();
    let _ = out.read_to_end(&mut pcm);
    let samples = pcm.get(skip..).unwrap_or_default().chunks_exact(2).take(CHUNK_SAMPLES * 2);
    *chunk.audio.lock().unwrap() = samples.map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
}

fn spawn(mut cmd: Command, chunk: &Chunk) -> Option<std::process::ChildStdout> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take()?;
    chunk.adopt(child).then_some(out)
}

/// 画面を出さずに動かすコマンド
pub fn background(program: PathBuf) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL: u32 = 0x4000;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL);
    }
    c
}

/// `ffmpeg` / `ffprobe` の場所。環境変数 `REVHS_FFMPEG` のフォルダ → 実行ファイルの隣 → PATH
pub fn tool(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let dirs = [
        std::env::var_os("REVHS_FFMPEG").map(PathBuf::from),
        std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_owned())),
    ];
    dirs.into_iter().flatten().map(|d| d.join(&file)).find(|p| p.is_file()).unwrap_or_else(|| file.into())
}

/// 動画の長さ [秒]。映像がない・読めないファイルは None
pub fn probe_seconds(path: &Path) -> Option<f64> {
    let out = background(tool("ffprobe"))
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_type:format=duration", "-of", "json"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    v["streams"].get(0)?;
    v["format"]["duration"].as_str()?.parse().ok().filter(|s: &f64| s.is_finite() && *s > 0.0)
}

/// ラベルに貼る小さな写真 (JPEG)
pub fn thumbnail(path: &Path, seconds: f64) -> Option<Vec<u8>> {
    let out = background(tool("ffmpeg"))
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss", &format!("{:.3}", seconds * 0.2), "-i"])
        .arg(path)
        .args(["-an", "-sn", "-frames:v", "1", "-vf", "scale=256:192:force_original_aspect_ratio=increase,crop=256:192,setsar=1"])
        .args(["-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-q:v", "4", "-f", "mjpeg", "-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    (!out.stdout.is_empty()).then_some(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunk_holds_whole_samples() {
        assert_eq!(sample_at(CHUNK as f64), CHUNK_SAMPLES as i64);
    }

    /// 動画を作って読み、区間の境目でも映像と音声が時刻どおりに並ぶことを確かめる (ffmpeg が必要)
    #[test]
    fn file_tracks_line_up_with_time() {
        let path = std::env::temp_dir().join(format!("revhs-test-{}.mp4", std::process::id()));
        // 明るさが 10 秒で黒から白に上がる映像と、1 秒ごとに音量が変わる 440 Hz
        let made = background(tool("ffmpeg"))
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=640x480:r=30,geq=lum='16+219*T/10':cb=128:cr=128"])
            .args(["-f", "lavfi", "-i", "aevalsrc='0.08*(1+floor(t))*sin(2*PI*440*t)':s=48000"])
            .args(["-t", "10", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("ffmpeg がないので飛ばす");
            return;
        }
        let seconds = probe_seconds(&path).unwrap();
        assert!((seconds - 10.0).abs() < 0.2, "{seconds}");
        let mut reel = Reel::file(&path, seconds);
        for track in [0i64, 100, 239, 240, 241, 400, 479, 480, 560] {
            let start = std::time::Instant::now();
            loop {
                reel.request(track as f64, 1.0);
                if reel.ready(track as f64) {
                    break;
                }
                assert!(start.elapsed().as_secs() < 20, "読めない");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let lines: Vec<_> = (0..HEIGHT).map(|line| Some(LineSource { track, line })).collect();
            let mut f = RgbFrame::new(WIDTH, HEIGHT);
            reel.compose(&lines, &mut f);
            let level = f.data[(240 * WIDTH + 377) * 3] as f64 / 255.0;
            let t = track as f64 / FIELD_RATE;
            assert!((level - t / 10.0).abs() < 0.02, "{track}: {level} / {}", t / 10.0);

            let mut a = vec![0.0f32; 2 * 4800];
            let at = (t.floor() + 0.5) * SAMPLE_RATE;
            reel.request(at / SAMPLE_RATE * FIELD_RATE, 1.0);
            while !reel.ready(at / SAMPLE_RATE * FIELD_RATE) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            reel.audio(at as i64, &mut a);
            let peak = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            // ffmpeg はモノラルを左右に 1/√2 ずつ振り分ける
            let want = 0.08 * (1.0 + t.floor() as f32) * std::f32::consts::FRAC_1_SQRT_2;
            assert!((peak - want).abs() < 0.02, "{track}: 音量 {peak} / {want}");
        }
        drop(reel);
        let _ = std::fs::remove_file(path);
    }
}
