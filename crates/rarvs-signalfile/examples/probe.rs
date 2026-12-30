//! 信号ファイルを復号して、状態と絵を確かめる。
//!
//! `probe <ファイル> [auto] [composite|tbc|<媒体の ID>] [ntsc|pal] [rate=40e6] [t2=µs] [bw=MHz] [at=秒] [fields=数] [invert] [png=出力] [dump=出力]`
//! `dump` は各フィールドの輝度 (またはコンポジット) を f32 の IRE で書き出す

use rarvs_composite::decoder::Decoder;
use rarvs_composite::frame::RgbaFrame;
use rarvs_composite::params::DecoderParams;
use rarvs_core::timing::TvStandard;
use rarvs_signalfile::{Pcm, Reader, SampleFormat, SignalKind, SignalSpec, flac_info, guess, inspect, rf_presets};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

fn pcm(spec: &SignalSpec) -> Result<Pcm, String> {
    match spec.sample {
        SampleFormat::Flac => Ok(Pcm::flac(&spec.path, &flac_info(&spec.path)?, spec.channel, || Ok(Command::new("ffmpeg")))),
        _ => Pcm::raw(&spec.path, spec.sample, spec.channels, spec.channel),
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let info = inspect(args.next().ok_or("ファイルを指定してください")?.as_ref())?;
    println!("{} bytes, flac {:?}", info.bytes, info.flac);
    let mut spec = info.spec.clone();
    let (mut at, mut fields, mut png, mut medium) = (0.0, 8, None, None);
    let (mut auto, mut dump) = (false, None);
    let (mut t2, mut bw) = (None, None);
    for a in args {
        let num = |v: &str| v.parse::<f64>().map_err(|e| format!("{v}: {e}"));
        match a.split_once('=') {
            Some(("rate", v)) => spec.sample_rate = num(v)?,
            Some(("at", v)) => at = num(v)?,
            Some(("t2", v)) => t2 = Some(num(v)? as f32),
            Some(("bw", v)) => bw = Some(num(v)? as f32),
            Some(("fields", v)) => fields = num(v)? as usize,
            Some(("dump", v)) => dump = Some(std::fs::File::create(v).map_err(|e| e.to_string())?),
            Some(("png", v)) => png = Some(v.to_string()),
            _ => match a.as_str() {
                "auto" => auto = true,
                "ntsc" => spec.standard = TvStandard::Ntsc,
                "pal" => spec.standard = TvStandard::Pal,
                "invert" => spec.invert = true,
                "composite" => spec.kind = SignalKind::Composite,
                "tbc" => spec.kind = SignalKind::Tbc,
                _ => medium = Some(a),
            },
        }
    }
    if let Some(m) = medium {
        spec.kind = SignalKind::Rf;
        spec.rf = rf_presets().iter().find(|p| p.id == m && p.standard == spec.standard).ok_or("知らない媒体です")?.rf;
    }
    if auto {
        let t = Instant::now();
        let g = guess(&info, pcm)?;
        println!("guess {:?} in {:.2} s", g.as_ref().map(|g| g.score), t.elapsed().as_secs_f64());
        spec = g.ok_or("判別できません")?.spec;
        let id = rf_presets().iter().find(|p| p.rf == spec.rf && p.standard == spec.standard).map(|p| p.id);
        println!("  {:?} {:?} {:?} {:.0} Hz invert {} {id:?}", spec.kind, spec.standard, spec.sample, spec.sample_rate, spec.invert);
    }
    spec.rf.t2_us = t2.unwrap_or(spec.rf.t2_us);
    spec.rf.video_bw_mhz = bw.unwrap_or(spec.rf.video_bw_mhz);
    let mut r = Reader::open(&spec, || pcm(&spec), at)?;
    println!("duration {:?}", r.duration());
    let std = spec.standard.spec();
    let (w, h) = std.image_size();
    let (mut dec, mut out) = (Decoder::new(std), RgbaFrame::new(w, h));
    let (mut busy, mut n) = (0.0, 0);
    for i in 0..fields {
        let t = Instant::now();
        let Some(d) = r.next_field()? else { break };
        busy += t.elapsed().as_secs_f64();
        n += 1;
        if i < 6 || i + 2 > fields {
            println!("{i:4} t {:.4} parity {} {:?}", d.time, d.field.parity, d.quality);
        }
        if let Some(f) = &mut dump {
            let bytes: Vec<u8> = d.field.data.iter().flat_map(|v| v.to_le_bytes()).collect();
            f.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        dec.decode_field(&d.field, &DecoderParams::default(), false, &mut out);
    }
    println!("{n} fields, {:.2} ms/field", busy * 1e3 / n.max(1) as f64);
    if let Some(path) = png {
        let mut c = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-i", "-", &path])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        c.stdin.take().unwrap().write_all(&out.data).map_err(|e| e.to_string())?;
        c.wait().map_err(|e| e.to_string())?;
    }
    Ok(())
}
