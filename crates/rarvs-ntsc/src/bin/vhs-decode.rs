//! Decode sampled baseband NTSC/PAL composite PCM into a PNG.
//!
//! This accepts the project's headerless composite raw format. It is not an
//! FM-RF demodulator; VHS RF captures must first be decoded to baseband.

use std::path::PathBuf;
use rarvs_ntsc::Params;
use rarvs_composite::decoder::Decoder;
use rarvs_composite::frame::{Field, RgbaFrame};
use rarvs_composite::TvStandard;
use rarvs_composite::timing::Standard;

#[derive(Clone, Copy)]
enum Format {
    U8,
    S8,
    S16Le,
}

struct Options {
    input: PathBuf,
    output: PathBuf,
    standard: TvStandard,
    format: Format,
    sample_rate: Option<f64>,
    upsample: usize,
    ire_lo: f32,
    ire_hi: f32,
}

fn usage() -> ! {
    eprintln!(
        "Usage: cargo run -p rarvs-ntsc --release --bin vhs-decode -- [options] <input.raw> <output.png>\n\
         Options:\n\
         \x20 --standard ntsc|pal     (default: ntsc)\n\
         \x20 --format u8|s8|s16le    (default: s8)\n\
         \x20 --sample-rate HZ       source PCM rate; default is 4fsc * --upsample\n\
         \x20 --upsample N           4fsc multiplier when --sample-rate is omitted (default: 2)\n\
         \x20 --ire-range LO:HI      IRE represented by minimum and maximum sample (default: rawout range)\n\
         Input must be headerless sampled baseband composite with its first sample at a field boundary."
    );
    std::process::exit(2)
}

fn parse() -> Options {
    let mut args = std::env::args().skip(1);
    let (mut standard, mut format, mut sample_rate, mut upsample) =
        (TvStandard::Ntsc, Format::S8, None, 2usize);
    let (mut ire_lo, mut ire_hi) = (None, None);
    let mut pos = Vec::new();
    while let Some(arg) = args.next() {
        let value =
            |args: &mut std::iter::Skip<std::env::Args>| args.next().unwrap_or_else(|| usage());
        match arg.as_str() {
            "--standard" => {
                standard = match value(&mut args).as_str() {
                    "ntsc" => TvStandard::Ntsc,
                    "pal" => TvStandard::Pal,
                    _ => usage(),
                }
            }
            "--format" => {
                format = match value(&mut args).to_ascii_lowercase().as_str() {
                    "u8" => Format::U8,
                    "s8" | "i8" => Format::S8,
                    "s16" | "s16le" | "i16" => Format::S16Le,
                    _ => usage(),
                }
            }
            "--sample-rate" => {
                sample_rate = Some(value(&mut args).parse().unwrap_or_else(|_| usage()))
            }
            "--upsample" => upsample = value(&mut args).parse().unwrap_or_else(|_| usage()),
            "--ire-range" => {
                let range = value(&mut args);
                let mut parts = range.split(':');
                ire_lo = Some(
                    parts
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or_else(|| usage()),
                );
                ire_hi = Some(
                    parts
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or_else(|| usage()),
                );
                if parts.next().is_some() {
                    usage();
                }
            }
            "-h" | "--help" => usage(),
            _ if arg.starts_with('-') => usage(),
            _ => pos.push(arg),
        }
    }
    let [input, output] = <[String; 2]>::try_from(pos).unwrap_or_else(|_| usage());
    let std = standard.spec();
    let (lo, hi) = (
        ire_lo.unwrap_or(std.ire.sync - 5.0),
        ire_hi.unwrap_or(std.ire.white + 35.0),
    );
    let sr = sample_rate.unwrap_or_else(|| 4.0 * std.fsc as f64 * upsample.max(1) as f64);
    if !sr.is_finite() || sr < std.fs as f64 || sr > 100_000_000.0 || hi <= lo {
        eprintln!("Invalid sample rate or IRE range");
        std::process::exit(2);
    }
    Options {
        input: input.into(),
        output: output.into(),
        standard,
        format,
        sample_rate,
        upsample,
        ire_lo: lo,
        ire_hi: hi,
    }
}

fn decode_samples(bytes: &[u8], format: Format, lo: f32, hi: f32) -> Result<Vec<f32>, String> {
    let (min, max, raw): (f64, f64, Vec<f64>) = match format {
        Format::U8 => (0.0, 255.0, bytes.iter().map(|&v| v as f64).collect()),
        Format::S8 => (
            -128.0,
            127.0,
            bytes.iter().map(|&v| (v as i8) as f64).collect(),
        ),
        Format::S16Le => {
            if bytes.len() % 2 != 0 {
                return Err("s16le input has an incomplete final sample".into());
            }
            let values = bytes
                .chunks_exact(2)
                .map(|v| i16::from_le_bytes([v[0], v[1]]) as f64)
                .collect();
            (-32768.0, 32767.0, values)
        }
    };
    let scale = (hi - lo) as f64 / (max - min);
    Ok(raw
        .into_iter()
        .map(|v| lo + ((v - min) * scale) as f32)
        .collect())
}

/// Linear fractional resampling to the decoder's exact 4fsc grid.
fn resample(input: &[f32], src_rate: f64, dst_rate: f64) -> Vec<f32> {
    let count = (input.len() as f64 * dst_rate / src_rate).floor() as usize;
    (0..count)
        .map(|i| {
            let x = i as f64 * src_rate / dst_rate;
            let a = x.floor() as usize;
            let b = (a + 1).min(input.len() - 1);
            let t = (x - a as f64) as f32;
            input[a] + (input[b] - input[a]) * t
        })
        .collect()
}

fn display_image(out: &RgbaFrame) -> image::RgbaImage {
    let image = image::RgbaImage::from_raw(out.width as u32, out.height as u32, out.data.clone())
        .expect("decoder output dimensions");
    image::imageops::resize(
        &image,
        (out.height * 4 / 3) as u32,
        out.height as u32,
        image::imageops::FilterType::Triangle,
    )
}

fn decode(std: &'static Standard, samples: &[f32]) -> Result<(RgbaFrame, usize), String> {
    let params = Params {
        standard: std.kind,
        ..Params::default()
    };
    let (width, height) = std.image_size();
    let (mut decoder, mut out) = (Decoder::new(std), RgbaFrame::new(width, height));
    let mut offset = 0;
    let mut fields = 0;
    while fields < 2
        || offset + std.stream_lines((fields & 1) as u8) * std.line_samples <= samples.len()
    {
        let parity = (fields & 1) as u8;
        let len = std.stream_lines(parity) * std.line_samples;
        if offset + len > samples.len() {
            break;
        }
        let mut field = Field::new(std);
        field.set_index(fields as u64);
        field.data[..len].copy_from_slice(&samples[offset..offset + len]);
        decoder.decode_field(&field, &params.decoder, false, &mut out);
        offset += len;
        fields += 1;
    }
    if fields < 2 {
        return Err(format!(
            "need at least two complete fields; decoded {fields}"
        ));
    }
    Ok((out, fields))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opt = parse();
    let std = opt.standard.spec();
    let src_rate = opt
        .sample_rate
        .unwrap_or_else(|| 4.0 * std.fsc as f64 * opt.upsample.max(1) as f64);
    let bytes = std::fs::read(&opt.input)?;
    let decoded = decode_samples(&bytes, opt.format, opt.ire_lo, opt.ire_hi)
        .map_err(std::io::Error::other)?;
    if decoded.len() < 2 {
        return Err("input contains too few samples".into());
    }
    let samples = resample(&decoded, src_rate, std.fs as f64);
    let (frame, fields) = decode(std, &samples).map_err(std::io::Error::other)?;
    display_image(&frame).save(&opt.output)?;
    println!(
        "decoded {fields} fields from {} samples ({src_rate:.0} Hz); wrote {}",
        decoded.len(),
        opt.output.display()
    );
    Ok(())
}
