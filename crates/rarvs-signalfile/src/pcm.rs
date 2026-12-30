//! 標本の列の読み込み。ファイルの形式によらず f32 (−1..1) にそろえる。

use crate::SampleFormat;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;

type Open = dyn Fn(u64) -> io::Result<Box<dyn Read + Send>> + Send + Sync;

/// 標本の取り出し方。`open` は指定した位置 (チャンネルをまとめて 1 と数える) から読む口を開く
#[derive(Clone)]
pub struct Pcm {
    open: Arc<Open>,
    format: SampleFormat,
    channels: usize,
    channel: usize,
    /// 全体の標本数 (分からなければ None)
    pub total: Option<u64>,
}

impl Pcm {
    pub fn new(
        open: impl Fn(u64) -> io::Result<Box<dyn Read + Send>> + Send + Sync + 'static,
        format: SampleFormat,
        channels: u16,
        channel: u16,
        total: Option<u64>,
    ) -> Self {
        let channels = channels.max(1) as usize;
        Self { open: Arc::new(open), format, channels, channel: (channel as usize).min(channels - 1), total }
    }

    /// ヘッダーのないファイル
    pub fn raw(path: &Path, format: SampleFormat, channels: u16, channel: u16) -> Result<Self, String> {
        let len = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
        let path = path.to_path_buf();
        if format == SampleFormat::Packed10 {
            let open = move |at: u64| -> io::Result<Box<dyn Read + Send>> {
                let mut f = File::open(&path)?;
                f.seek(SeekFrom::Start(at / 4 * 5))?;
                let mut unpack = Unpack10 { inner: BufReader::with_capacity(1 << 20, f), out: [0; 8], used: 8 };
                io::copy(&mut (&mut unpack).take(at % 4 * 2), &mut io::sink())?;
                Ok(Box::new(unpack))
            };
            return Ok(Self::new(open, format, 1, 0, Some(len / 5 * 4)));
        }
        let frame = format.bytes() as u64 * channels.max(1) as u64;
        let open = move |at: u64| -> io::Result<Box<dyn Read + Send>> {
            let mut f = File::open(&path)?;
            f.seek(SeekFrom::Start(at * frame))?;
            Ok(Box::new(f))
        };
        Ok(Self::new(open, format, channels, channel, Some(len / frame)))
    }

    /// FLAC。`command` は ffmpeg のコマンドを作る (引数は付けない)
    pub fn flac(
        path: &Path,
        info: &FlacInfo,
        channel: u16,
        command: impl Fn() -> Result<Command, String> + Send + Sync + 'static,
    ) -> Self {
        let (path, rate) = (path.to_path_buf(), info.rate.max(1));
        let open = move |at: u64| -> io::Result<Box<dyn Read + Send>> {
            let mut c = command().map_err(io::Error::other)?;
            c.args(["-v", "error", "-nostdin"]);
            if at > 0 {
                c.args(["-ss", &format!("{:.6}", at as f64 / rate as f64)]);
            }
            c.arg("-i").arg(&path).args(["-map", "0:a:0", "-f", "s16le", "-"]);
            let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            let out = child.stdout.take().unwrap();
            Ok(Box::new(Piped { child, out }))
        };
        Self::new(open, SampleFormat::Flac, info.channels, channel, info.total)
    }

    /// `at` から最大 `count` 標本を読む
    pub fn samples(&self, at: u64, count: usize) -> Result<Vec<f32>, String> {
        let mut out = Vec::new();
        self.reader(at)?.read(count, &mut out)?;
        Ok(out)
    }

    pub(crate) fn reader(&self, at: u64) -> Result<PcmReader, String> {
        let inner = (self.open)(at).map_err(|e| format!("信号ファイルを開けません: {e}"))?;
        Ok(PcmReader { inner, pcm: self.clone(), bytes: Vec::new() })
    }
}

/// 外のデコーダーの出力。読むのをやめたら、デコーダーも止める
struct Piped {
    child: Child,
    out: ChildStdout,
}

impl Read for Piped {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.out.read(buf)
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 10 bit の標本 4 つを 5 バイトに詰めた並び (上位ビットから) を、16 bit に展開する
struct Unpack10<R> {
    inner: R,
    out: [u8; 8],
    used: usize,
}

impl<R: Read> Read for Unpack10<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            if self.used == 8 {
                let mut b = [0u8; 5];
                match self.inner.read_exact(&mut b) {
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                    r => r?,
                }
                let v = b.iter().fold(0u64, |v, b| v << 8 | *b as u64);
                for k in 0..4 {
                    let x = (v >> (30 - 10 * k) & 0x3ff) as i32 - 512;
                    self.out[2 * k..2 * k + 2].copy_from_slice(&((x * 64) as i16).to_le_bytes());
                }
                self.used = 0;
            }
            let k = (8 - self.used).min(buf.len() - n);
            buf[n..n + k].copy_from_slice(&self.out[self.used..self.used + k]);
            self.used += k;
            n += k;
        }
        Ok(n)
    }
}

pub(crate) struct PcmReader {
    inner: Box<dyn Read + Send>,
    pcm: Pcm,
    bytes: Vec<u8>,
}

impl PcmReader {
    /// 最大 `count` 標本を `out` に足し、足した数を返す (足りなければファイルの終わり)
    pub fn read(&mut self, count: usize, out: &mut Vec<f32>) -> Result<usize, String> {
        let frame = self.pcm.format.bytes() * self.pcm.channels;
        self.bytes.clear();
        (&mut self.inner)
            .take((count * frame) as u64)
            .read_to_end(&mut self.bytes)
            .map_err(|e| format!("信号ファイルを読めません: {e}"))?;
        let at = self.pcm.format.bytes() * self.pcm.channel;
        let frames = self.bytes.chunks_exact(frame).map(|f| &f[at..]);
        let n = frames.len();
        convert(self.pcm.format, frames, out);
        Ok(n)
    }
}

pub(crate) fn convert<'a>(format: SampleFormat, frames: impl Iterator<Item = &'a [u8]>, out: &mut Vec<f32>) {
    match format {
        SampleFormat::U8 => out.extend(frames.map(|b| (b[0] as f32 - 127.5) / 127.5)),
        SampleFormat::S8 => out.extend(frames.map(|b| (b[0] as i8 as f32 + 0.5) / 127.5)),
        SampleFormat::U16 => out.extend(frames.map(|b| (u16::from_le_bytes([b[0], b[1]]) as f32 - 32767.5) / 32767.5)),
        SampleFormat::S16 | SampleFormat::Packed10 | SampleFormat::Flac => {
            out.extend(frames.map(|b| (i16::from_le_bytes([b[0], b[1]]) as f32 + 0.5) / 32767.5))
        }
    }
}

/// FLAC の STREAMINFO
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FlacInfo {
    /// ヘッダーの標本化周波数 [Hz]。RF の取り込みでは、実際の 1/1000 が書かれていることが多い
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub total: Option<u64>,
}

pub fn flac_info(path: &Path) -> Result<FlacInfo, String> {
    let err = || "FLAC ファイルではありません".to_string();
    let mut head = Vec::new();
    File::open(path).map_err(|e| format!("{}: {e}", path.display()))?.take(400).read_to_end(&mut head).map_err(|_| err())?;
    if head.starts_with(b"OggS") {
        // Ogg に入れた FLAC (ld-decode の .ldf): ページのヘッダー、0x7F "FLAC"、版 2 バイト、ヘッダーの数 2 バイト
        let skip = 27 + *head.get(26).ok_or_else(err)? as usize;
        if head.get(skip..skip + 5) != Some(b"\x7fFLAC") {
            return Err(err());
        }
        head.drain(..skip + 9);
    }
    // "fLaC"、ブロックのヘッダー (種類 0 = STREAMINFO、4 バイト)、STREAMINFO (34 バイト)
    if head.len() < 42 || &head[..4] != b"fLaC" || head[4] & 0x7f != 0 {
        return Err(err());
    }
    // 最小・最大のブロック長とフレーム長 (10 バイト) の後の 64 bit: 周波数 20、チャンネル 3、ビット数 5、標本数 36
    let v = u64::from_be_bytes(head[18..26].try_into().unwrap());
    let (channels, bits) = ((v >> 41 & 7) as u16 + 1, (v >> 36 & 31) as u16 + 1);
    let mut total = v & 0xf_ffff_ffff;
    // 長い取り込みでは、標本数を 32 bit で書いて桁があふれたものがある。圧縮前より大きいファイルはないので、入る長さまで戻す
    let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    while total > 0 && total * (channels as u64 * bits as u64) / 8 < bytes.saturating_sub(1 << 20) {
        total += 1 << 32;
    }
    Ok(FlacInfo {
        rate: (v >> 44) as u32,
        channels,
        bits,
        total: (total > 0).then_some(total),
    })
}
