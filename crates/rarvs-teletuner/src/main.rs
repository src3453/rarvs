//! 文字放送チューナーのシミュレーター。
//!
//! ```text
//! rarvs-teletuner <信号.s8 | packet34.bin> [--vfs V] [--line N] [--standard]        ウィンドウで動かす (feature "app")
//!   … --program 200 --page 7 --seconds 10 [--wav 音.wav] [--ppm 画面.ppm]           書き出し
//! ```
//!
//! 文字の書体は `--font 名前` (rarvs_osd_modern_regular、jiskan24、フォントファイルのパスなど) で選ぶ。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rarvs_composite::frame::RgbaFrame;
use rarvs_composite::teletext::ROM_FONT;
use rarvs_teletuner::source::{self, Received, Signal};
use rarvs_teletuner::{Profile, Tuner};

#[cfg(feature = "app")]
mod app;

const SIZE: (usize, usize) = (640, 480);
const WAV_RATE: u32 = 48_000;

struct Options {
    input: PathBuf,
    signal: Signal,
    profile: Profile,
    program: Option<u16>,
    page: u8,
    seconds: f64,
    wav: Option<PathBuf>,
    ppm: Option<PathBuf>,
    font: String,
}

fn options() -> Result<Options, String> {
    let mut input = None;
    let mut o = Options {
        input: PathBuf::new(),
        signal: Signal::default(),
        profile: Profile::TU_TX100,
        program: None,
        page: 1,
        seconds: 10.0,
        wav: None,
        ppm: None,
        font: ROM_FONT.into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        fn number<T: std::str::FromStr>(name: &str, v: Option<String>) -> Result<T, String> {
            v.and_then(|v| v.parse().ok()).ok_or(format!("{name} の値が読めません"))
        }
        match a.as_str() {
            "--vfs" => o.signal.full_scale_volts = number(&a, args.next())?,
            "--line" => o.signal.line = number(&a, args.next())?,
            "--standard" => o.profile = Profile::STANDARD,
            "--program" => o.program = Some(number(&a, args.next())?),
            "--page" => o.page = number(&a, args.next())?,
            "--seconds" => o.seconds = number(&a, args.next())?,
            "--wav" => o.wav = args.next().map(Into::into),
            "--font" => o.font = number(&a, args.next())?,
            "--ppm" => o.ppm = args.next().map(Into::into),
            _ if a.starts_with("--") => return Err(format!("{a} は使えません")),
            _ => input = Some(PathBuf::from(a)),
        }
    }
    o.input = input.ok_or("信号 (.s8) か生ダンプ (packet34.bin) を指定してください")?;
    Ok(o)
}

/// ページを受けてから `seconds` 秒ぶんの音と、最後の画面を書き出す
fn export(o: &Options, fields: &[Received]) -> Result<(), String> {
    let mut t = Tuner::new(o.profile, WAV_RATE);
    t.set_font(&o.font);
    t.select(o.program.unwrap_or(0), o.page);
    let mut audio = Vec::new();
    let length = (o.seconds * f64::from(WAV_RATE)) as usize;
    // 1 周目の途中で始まるデータグループもあるので、2 周で受けられなければ、ない
    for (i, f) in fields.iter().cycle().enumerate() {
        let samples = t.field([f.clone()]);
        if t.showing() {
            audio.extend(samples);
        } else if i > 2 * fields.len() {
            return Err(t.status());
        }
        if audio.len() >= length {
            break;
        }
    }
    println!("{}", t.status());
    for s in t.sounds() {
        println!("付加音: 音番号 {:?}、Tu {} ms、{} パート", s.number, s.tu_ms, s.parts.len());
    }
    if let Some(p) = &o.wav {
        write(p, &wav(&audio[..length]))?;
    }
    if let Some(p) = &o.ppm {
        let mut f = RgbaFrame::new(SIZE.0, SIZE.1);
        t.render(&mut f);
        let rgb = f.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]);
        write(p, &format!("P6\n{} {}\n255\n", SIZE.0, SIZE.1).into_bytes().into_iter().chain(rgb).collect::<Vec<_>>())?;
    }
    Ok(())
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

/// 16 ビット・モノラルの WAV
fn wav(x: &[f32]) -> Vec<u8> {
    let bytes = x.len() as u32 * 2;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    w.extend([WAV_RATE, WAV_RATE * 2].iter().flat_map(|v| v.to_le_bytes()));
    w.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    w.extend(x.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()));
    w
}

fn run() -> Result<(), String> {
    let o = options()?;
    let fields = source::open(&o.input, o.signal)?;
    let good = fields.iter().flatten().count();
    println!("{} フィールド、受信 {good} パケット", fields.len());
    if o.wav.is_some() || o.ppm.is_some() {
        return export(&o, &fields);
    }
    #[cfg(feature = "app")]
    return app::run(&fields, o.profile, o.program.map(|p| (p, o.page)), &o.font);
    #[cfg(not(feature = "app"))]
    Err("ウィンドウで動かすには --features app を付けてビルドしてください".into())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
