//! 受信するパケットの読み込み。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use rarvs_composite::rawout::{RawChannel, RawOptions, RawWriter, SampleFormat};
use rarvs_composite::timing::{NTSC, Standard};
use rarvs_composite::vbi;
use rarvs_jtes::{Packet, fec};

/// 1 フィールドで受けたパケットと、訂正したビット数。受け損ねれば None
pub type Received = Option<(Packet, usize)>;

/// 信号ファイルの読み方
#[derive(Clone, Copy, Debug)]
pub struct Signal {
    /// DAC の最大コードの電圧 [V] (`fl2k_file` 用の信号を作ったときの値)
    pub full_scale_volts: f32,
    /// データを載せたライン (第 1 フィールド)
    pub line: usize,
}

impl Default for Signal {
    fn default() -> Self {
        Signal { full_scale_volts: 1.286, line: 14 }
    }
}

/// 拡張子が .s8 なら信号、ほかは生ダンプとして読む
pub fn open(path: &Path, signal: Signal) -> Result<Vec<Received>, String> {
    let is_signal = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("s8"));
    let fields = if is_signal { read_signal(path, signal) } else { read_packets(path) }
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if fields.iter().all(Option::is_none) {
        return Err(format!("{}: JTES のパケットが見つかりません", path.display()));
    }
    Ok(fields)
}

/// 生ダンプ (`*_packet34.bin`): 1 フィールドに 1 パケット、272 ビット = 34 バイト、b1 (LSB) が先
fn read_packets(path: &Path) -> std::io::Result<Vec<Received>> {
    const BYTES: usize = fec::N / 8;
    let data = std::fs::read(path)?;
    let packet = |b: &[u8]| Packet::decode(&std::array::from_fn(|i| b[i / 8] >> (i % 8) & 1 == 1));
    Ok(data.chunks_exact(BYTES).map(packet).collect())
}

/// NTSC コンポジットの信号 (符号付き 8 ビット、4fsc の 2 倍)。データのラインだけを読む
fn read_signal(path: &Path, signal: Signal) -> std::io::Result<Vec<Received>> {
    const UPSAMPLE: usize = 2;
    let std: &'static Standard = &NTSC;
    let opts = RawOptions::new(std, SampleFormat::S8, UPSAMPLE).with_full_scale_volts(std, signal.full_scale_volts);
    let delay = RawWriter::new(std::io::sink(), std, opts, RawChannel::Composite).latency();
    let ls = std.line_samples;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut out = Vec::new();
    let mut start = 0;
    for field in 0u64.. {
        let parity = (field & 1) as u8;
        let line = signal.line + if parity == 1 { std.frame_total_lines / 2 + 1 } else { 0 };
        let at = (0..40).find(|&l| std.line_number(std.stream_line(l, 0, parity)).1 == line);
        let lines = std.stream_lines(parity).min(std.raster_lines);
        let end = start + (lines * ls * UPSAMPLE) as u64;
        if end > len {
            break;
        }
        let mut raw = vec![0; ls * UPSAMPLE];
        let packet = match at {
            Some(l) => {
                file.seek(SeekFrom::Start(start + (l * ls * UPSAMPLE + delay) as u64))?;
                file.read_exact(&mut raw)?;
                let ire = |b: u8| (f32::from(b as i8) + 128.0) / 255.0 * (opts.ire_hi - opts.ire_lo) + opts.ire_lo;
                let y: Vec<f32> = raw.iter().step_by(UPSAMPLE).map(|&b| ire(b)).collect();
                vbi::slice_jtes(std, &y)
            }
            None => None,
        };
        out.push(packet);
        start = end;
    }
    Ok(out)
}
