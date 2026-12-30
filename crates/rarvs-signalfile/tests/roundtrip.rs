//! 合成した信号をファイルに書き、読み戻した絵と元の絵を比べる。

use rarvs_composite::decoder::Decoder;
use rarvs_composite::encoder::encode_field_yc;
use rarvs_composite::frame::{Field, RgbaFrame, VideoFrame};
use rarvs_composite::params::{DecoderParams, EncoderParams};
use rarvs_composite::pattern::color_bars;
use rarvs_composite::rawout::{self, RawChannel, RawOptions, RawWriter};
use rarvs_core::timing::TvStandard::{self, Ntsc, Pal};
use rarvs_signalfile::{Decoded, Pcm, Reader, RfParams, SampleFormat, SignalKind, SignalSpec, guess, inspect, rf_presets};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

/// テストごとの一時ファイル。終わったら消す
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!("rarvs-signalfile-{}-{name}", std::process::id())))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn picture(std: TvStandard) -> VideoFrame {
    let rgb = color_bars(std.spec());
    let mut v = VideoFrame::new(rgb.width, rgb.height);
    v.data.iter_mut().zip(&rgb.data).for_each(|(o, i)| *o = *i as f32 / 255.0);
    // 下は縦横に波打つ模様にして、縦と横のずれを両方測れるようにする
    for y in v.height * 5 / 6..v.height {
        for x in 0..v.width {
            let level = 0.5 + 0.35 * (TAU as f32 * x as f32 / 37.0).sin() * (TAU as f32 * y as f32 / 23.0).sin();
            v.data[(y * v.width + x) * 3..][..3].fill(level);
        }
    }
    v
}

/// カラーバーの Y/C を分けたフィールドの並び
fn fields(std: TvStandard, count: u64) -> Vec<Field> {
    let s = std.spec();
    let frame = picture(std);
    (0..count)
        .map(|i| {
            let mut f = Field::new(s);
            f.set_index(i);
            f.set_separate(true);
            encode_field_yc(&frame, &mut f, &EncoderParams::default());
            f
        })
        .collect()
}

/// 4fsc の `up` 倍の raw
fn raw(std: TvStandard, fields: &[Field], channel: RawChannel, format: rawout::SampleFormat, up: usize) -> Vec<u8> {
    let s = std.spec();
    let mut w = RawWriter::new(Vec::new(), s, RawOptions::new(s, format, up), channel);
    fields.iter().for_each(|f| w.write_field(f).unwrap());
    w.into_inner()
}

/// Y と C を足したもの
fn composite(fields: &[Field]) -> Vec<Field> {
    fields
        .iter()
        .map(|f| {
            let mut out = f.clone();
            out.data.iter_mut().zip(&f.chroma).for_each(|(y, c)| *y += c);
            out.set_separate(false);
            out
        })
        .collect()
}

/// 連続した波形 [IRE]
fn wave(std: TvStandard, fields: &[Field], channel: RawChannel, up: usize) -> Vec<f64> {
    let s = std.spec();
    let o = RawOptions::new(s, rawout::SampleFormat::S16Le, up);
    let (lo, k) = (o.ire_lo as f64, (o.ire_hi - o.ire_lo) as f64 / 65535.0);
    let center = if channel == RawChannel::Chroma { 0.5 * (o.ire_lo + o.ire_hi) as f64 } else { 0.0 };
    raw(std, fields, channel, rawout::SampleFormat::S16Le, up)
        .chunks_exact(2)
        .map(|b| (i16::from_le_bytes([b[0], b[1]]) as f64 + 32768.0) * k + lo - center)
        .collect()
}

/// 4fsc の 2 倍の波形を、`rate` で `tbe` [s] だけ揺らして標本化し直す (直線補間)
fn resample(x: &[f64], from: f64, rate: f64, tbe: impl Fn(f64) -> f64) -> Vec<f64> {
    let n = ((x.len() as f64 / from - 1e-3) * rate) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / rate;
            let p = ((t + tbe(t)) * from).max(0.0);
            let k = p as usize;
            x[k] + (x[k + 1] - x[k]) * (p - k as f64)
        })
        .collect()
}

/// RF を作る。テープなら色を低域に移し、ラインごとに 90° 回す (`track` の向き)
fn rf(std: TvStandard, fields: &[Field], p: &RfParams, rate: f64, tbe: impl Fn(f64) -> f64 + Copy) -> Vec<f64> {
    let s = std.spec();
    let from = 2.0 * rarvs_signalfile::nominal_fs(s);
    let tape = p.color_under_khz > 0.0;
    let y = wave(std, fields, if tape { RawChannel::Luma } else { RawChannel::Composite }, 2);
    let y = resample(&y, from, rate, tbe);
    // プリエンファシス (1 + s t1) / (1 + s t2)
    let (k, t1, t2) = (2.0 * rate, p.t1_us as f64 * 1e-6, p.t2_us as f64 * 1e-6);
    let a0 = 1.0 + k * t2;
    let (b0, b1, a1) = ((1.0 + k * t1) / a0, (1.0 - k * t1) / a0, (1.0 - k * t2) / a0);
    let (mut px, mut py, mut phase) = (0.0, 0.0, 0.0f64);
    let slope = (p.white_mhz - p.sync_mhz) as f64 * 1e6 / (s.ire.white - s.ire.sync) as f64;
    let mut out: Vec<f64> = y
        .iter()
        .map(|&x| {
            let e = b0 * x + b1 * px - a1 * py;
            (px, py) = (x, e);
            let e = e.clamp(s.ire.sync as f64 - 100.0, s.ire.white as f64 + 100.0);
            phase = (phase + TAU * (p.sync_mhz as f64 * 1e6 + slope * (e - s.ire.sync as f64)) / rate) % TAU;
            phase.sin()
        })
        .collect();
    if tape {
        let c = wave(std, fields, RawChannel::Chroma, 2);
        let c = resample(&c, from, rate, |t| tbe(t));
        let fsc = rarvs_signalfile::nominal_fs(s) / 4.0;
        // 直交検波は 2 fsc を副搬送波 1 周期の平均で除く
        let n = (rate / fsc).round() as usize;
        let base: Vec<(f64, f64)> = c
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = i as f64 / rate;
                let (sn, cs) = (TAU * fsc * (t + tbe(t))).sin_cos();
                (2.0 * v * cs, -2.0 * v * sn)
            })
            .collect();
        let line = s.line_samples as f64 * 2.0 / from;
        let field_time = s.total_lines_per_field * line;
        let half = n / 2;
        for i in 0..out.len() - n {
            let z = base[i..i + n].iter().fold((0.0, 0.0), |a, b| (a.0 + b.0 / n as f64, a.1 + b.1 / n as f64));
            let t = (i as f64 + 0.5 * (n - 1) as f64) / rate;
            let tt = t + tbe(t);
            let track = if (tt / field_time) as i64 % 2 == 0 { -1.0 } else if s.is_pal() { 0.0 } else { 1.0 };
            let turn = track * 0.25 * (tt / line).floor();
            let (sn, cs) = (TAU * (p.color_under_khz as f64 * 1e3 * tt + turn)).sin_cos();
            // NTSC の VHS は、バーストだけを 2 倍で記録する
            let n = (tt / line).fract() * s.line_samples as f64;
            let vhs = !s.is_pal() && (620.0..640.0).contains(&p.color_under_khz);
            let burst = vhs && (s.burst_start as f64 - 6.0..s.burst_end as f64 + 6.0).contains(&n);
            let z = if burst { (2.0 * z.0, 2.0 * z.1) } else { z };
            // 差の周波数をとるので、位相は逆向きになる
            out[i + half] = 0.8 * out[i + half] + 0.01 * (z.0 * cs + z.1 * sn);
        }
    }
    out
}

fn quantize(x: &[f64]) -> Vec<u8> {
    let peak = x.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    x.iter().map(|v| (v / peak * 110.0).round() as i8 as u8).collect()
}

fn spec(path: &Path, std: TvStandard, kind: SignalKind, sample: SampleFormat, rate: f64) -> SignalSpec {
    SignalSpec { kind, standard: std, sample, sample_rate: rate, ..inspect(path).unwrap().spec }
}

fn open(spec: &SignalSpec, at: f64) -> Reader {
    Reader::open(spec, || Pcm::raw(&spec.path, spec.sample, spec.channels, spec.channel), at).unwrap()
}

fn read_all(r: &mut Reader) -> Vec<Decoded> {
    std::iter::from_fn(|| r.next_field().unwrap()).collect()
}

fn show<'a>(std: TvStandard, fields: impl Iterator<Item = &'a Field>) -> RgbaFrame {
    let (w, h) = std.spec().image_size();
    let (mut d, mut out) = (Decoder::new(std.spec()), RgbaFrame::new(w, h));
    for f in fields {
        d.decode_field(f, &DecoderParams::default(), false, &mut out);
    }
    out
}

/// `RARVS_DUMP` のフォルダーに絵を書く (調べるとき用)
fn dump(name: &str, f: &RgbaFrame) {
    if let Some(dir) = std::env::var_os("RARVS_DUMP") {
        let mut b = format!("P6 {} {} 255\n", f.width, f.height).into_bytes();
        b.extend(f.data.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
        std::fs::write(Path::new(&dir).join(format!("{name}.ppm")), b).unwrap();
    }
}

/// 元の絵との比較: (バーの色の最大の誤差 [0..255]、横ずれ [標本]、縦ずれ [ライン])
fn compare(got: &RgbaFrame, want: &RgbaFrame) -> (f64, f64, i32) {
    let (w, h) = (want.width, want.height);
    let mean = |f: &RgbaFrame, bar: usize, c: usize| {
        let (x0, x1) = ((bar * w / 7) + w / 28, (bar + 1) * w / 7 - w / 28);
        let mut sum = 0.0;
        for y in h / 5..h / 2 {
            sum += (x0..x1).map(|x| f.data[(y * w + x) * 4 + c] as f64).sum::<f64>();
        }
        sum / ((x1 - x0) * (h / 2 - h / 5)) as f64
    };
    let color = (0..7).flat_map(|b| (0..3).map(move |c| (b, c))).map(|(b, c)| (mean(got, b, c) - mean(want, b, c)).abs()).fold(0.0, f64::max);
    if std::env::var_os("RARVS_DUMP").is_some() {
        for b in 0..7 {
            println!("      {b}: {:?} / {:?}", [0, 1, 2].map(|c| mean(got, b, c).round()), [0, 1, 2].map(|c| mean(want, b, c).round()));
        }
    }
    // 波打つ模様の部分で、一番重なるずれを放物線で補間して求める
    let row = |f: &RgbaFrame, y: i32, x: i32| f.data[(y as usize * w + x as usize) * 4 + 1] as f64;
    let cost = |dx: i32, dy: i32| {
        (h as i32 * 5 / 6 + 8..h as i32 - 8)
            .step_by(3)
            .flat_map(|y| (60..w as i32 / 2).map(move |x| (y, x)))
            .map(|(y, x)| (row(got, y + dy, x + dx) - row(want, y, x)).powi(2))
            .sum::<f64>()
    };
    let (dx, dy) = (-6..=6)
        .flat_map(|dy| (-6..=6).map(move |dx| (dx, dy)))
        .min_by(|a, b| cost(a.0, a.1).total_cmp(&cost(b.0, b.1)))
        .unwrap();
    let (a, b, c) = (cost(dx - 1, dy), cost(dx, dy), cost(dx + 1, dy));
    (color, dx as f64 + 0.5 * (a - c) / (a - 2.0 * b + c).max(1e-9), dy)
}

/// 揺れの大きさは民生用のテープ程度 (±0.3 µs のゆっくりした揺れ)
fn wobble(t: f64) -> f64 {
    0.3e-6 * (1.0 + (TAU * 31.0 * t).sin())
}

#[test]
fn composite_file_reads_back() {
    for std in [Ntsc, Pal] {
        let source = composite(&fields(std, 10));
        let want = show(std, source.iter());
        for (name, format, sample) in
            [("s8", rawout::SampleFormat::S8, SampleFormat::S8), ("s16", rawout::SampleFormat::S16Le, SampleFormat::S16)]
        {
            let up = if name == "s8" { 2 } else { 1 };
            let file = Temp::new(&format!("composite-{std:?}.{name}"));
            std::fs::write(&file.0, raw(std, &source, RawChannel::Composite, format, up)).unwrap();
            let spec = spec(&file.0, std, SignalKind::Composite, sample, up as f64 * rarvs_signalfile::nominal_fs(std.spec()));
            let got = read_all(&mut open(&spec, 0.0));
            assert!(got.len() >= 8, "{}", got.len());
            assert!(got.windows(2).all(|w| w[0].field.parity != w[1].field.parity));
            assert!(got.iter().all(|d| d.quality.lines > 0.99 && d.quality.vsync && d.quality.burst > 0.99), "{:?}", got[0].quality);
            let shown = show(std, got.iter().map(|d| &d.field));
            dump(&format!("composite-{std:?}-{name}"), &shown);
            let (color, dx, dy) = compare(&shown, &want);
            println!("composite {std:?} {name}: color {color:.2} dx {dx:.3} dy {dy}");
            assert!(color < 3.0 && dx.abs() < 0.15 && dy == 0, "{std:?} {name}: {color} {dx} {dy}");
        }
    }
}

#[test]
fn rf_reads_back_and_is_recognized() {
    let list: Vec<_> = rf_presets().into_iter().filter(|p| matches!(p.id, "vhs" | "svhs" | "ld")).collect();
    std::thread::scope(|scope| {
        for p in &list {
            scope.spawn(move || {
                let std = p.standard;
                let mut source = fields(std, 10);
                if p.id == "ld" {
                    source = composite(&source);
                }
                let want = show(std, source.iter());
                let file = Temp::new(&format!("{}-{std:?}.s8", p.id));
                std::fs::write(&file.0, quantize(&rf(std, &source, &p.rf, 40e6, wobble))).unwrap();
                let spec = SignalSpec { rf: p.rf, ..spec(&file.0, std, SignalKind::Rf, SampleFormat::S8, 40e6) };
                let got = read_all(&mut open(&spec, 0.0));
                let q = got[2].quality;
                let shown = show(std, got.iter().map(|d| &d.field));
                dump(&format!("{}-{std:?}", p.id), &shown);
                let (color, dx, dy) = compare(&shown, &want);
                println!("{} {std:?}: {} fields, color {color:.2} dx {dx:.3} dy {dy} {q:?}", p.id, got.len());
                let g = guess(&inspect(&file.0).unwrap(), |s| Pcm::raw(&s.path, s.sample, s.channels, s.channel)).unwrap();
                let id = |rf| rf_presets().iter().find(|q| q.rf == rf && q.standard == std).map(|q| q.id);
                println!("   guess {:?}", g.as_ref().map(|g| (g.score, g.spec.kind, g.spec.standard, g.spec.sample_rate, id(g.spec.rf))));
                assert!(got.len() >= 7 && q.lines > 0.99 && q.vsync && q.burst > 0.9, "{} {std:?}: {q:?}", p.id);
                // テープの色は、バーストで決める彩度が 5 % ほど低めに出る
                assert!(color < if p.id == "ld" { 12.0 } else { 22.0 } && dx.abs() < 1.0 && dy == 0, "{} {std:?}: {color} {dx} {dy}", p.id);
                let g = g.unwrap().spec;
                assert_eq!((g.kind, g.standard, g.sample_rate, id(g.rf)), (SignalKind::Rf, std, 40e6, Some(p.id)));
            });
        }
    });
}

#[test]
fn seeking_lands_on_the_same_field() {
    let std = Ntsc;
    let source = fields(std, 12);
    let file = Temp::new("seek.s8");
    std::fs::write(&file.0, raw(std, &source, RawChannel::Composite, rawout::SampleFormat::S8, 2)).unwrap();
    let spec = spec(&file.0, std, SignalKind::Composite, SampleFormat::S8, 2.0 * rarvs_signalfile::nominal_fs(std.spec()));
    let all = read_all(&mut open(&spec, 0.0));
    let seek = open(&spec, 0.08).next_field().unwrap().unwrap();
    let same = all.iter().min_by(|a, b| (a.time - seek.time).abs().total_cmp(&(b.time - seek.time).abs())).unwrap();
    assert!((same.time - seek.time).abs() < 1e-7 && same.field.parity == seek.field.parity, "{} {}", same.time, seek.time);
    assert!((0.08..0.1).contains(&seek.time));
}

#[test]
fn inverted_signal_is_recognized() {
    let source = fields(Pal, 8);
    let file = Temp::new("inverted.u8");
    let mut bytes = raw(Pal, &source, RawChannel::Composite, rawout::SampleFormat::U8, 2);
    bytes.iter_mut().for_each(|b| *b = 255 - *b);
    std::fs::write(&file.0, bytes).unwrap();
    let g = guess(&inspect(&file.0).unwrap(), |s| Pcm::raw(&s.path, s.sample, s.channels, s.channel)).unwrap().unwrap().spec;
    assert_eq!((g.kind, g.standard, g.sample, g.invert), (SignalKind::Composite, Pal, SampleFormat::U8, true));
    assert!((g.sample_rate / (2.0 * rarvs_signalfile::nominal_fs(Pal.spec())) - 1.0).abs() < 1e-6);
}

#[test]
fn packed_ten_bit_samples_unpack_from_any_position() {
    let values: Vec<u16> = (0..64).map(|i| (i * 37 % 1024) as u16).collect();
    let bytes: Vec<u8> = values
        .chunks_exact(4)
        .flat_map(|c| c.iter().fold(0u64, |v, x| v << 10 | *x as u64).to_be_bytes()[3..].to_vec())
        .collect();
    let file = Temp::new("packed.lds");
    std::fs::write(&file.0, bytes).unwrap();
    let pcm = Pcm::raw(&file.0, SampleFormat::Packed10, 1, 0).unwrap();
    assert_eq!(pcm.total, Some(64));
    for at in [0u64, 1, 6, 63] {
        let got = pcm.samples(at, 100).unwrap();
        assert_eq!(got.len(), 64 - at as usize);
        for (g, v) in got.iter().zip(&values[at as usize..]) {
            assert!((g * 512.0 + 512.0 - *v as f32).abs() < 0.1, "{g} {v}");
        }
    }
}

#[test]
fn separated_time_base_corrected_files_read_back() {
    for std in [Ntsc, Pal] {
        let s = std.spec();
        let (blank, white) = if std == Pal { (16384.0, 54016.0) } else { (15360.0, 51200.0) };
        let source = fields(std, 6);
        let file = Temp::new(&format!("split-{std:?}.tbc"));
        let chroma = Temp(file.0.with_file_name(format!("{}_chroma.tbc", file.0.file_stem().unwrap().to_str().unwrap())));
        // 連続したストリームを、ファイルの決まり (第 1 フィールドはライン 1 から) で切り分ける
        let write = |to: &Path, lines: &dyn Fn(&Field, usize) -> Vec<f32>, zero: f32| {
            let mut stream = vec![zero; s.line_samples * (s.raster_first_line[0] - 1)];
            source.iter().for_each(|f| (0..s.stream_lines(f.parity)).for_each(|l| stream.extend(lines(f, l))));
            let mut out = Vec::new();
            for i in 0..5usize {
                let first = i / 2 * s.frame_total_lines + if i % 2 == 0 { 0 } else { s.frame_total_lines / 2 + 1 };
                let rows = s.frame_total_lines / 2 + 1;
                let from = first * s.line_samples;
                let part = stream[from..(from + rows * s.line_samples).min(stream.len())].iter();
                out.extend(part.flat_map(|v| (v.round().clamp(0.0, 65535.0) as u16).to_le_bytes()));
            }
            std::fs::write(to, out).unwrap();
        };
        let k = (white - blank) / (s.ire.white - s.ire.blank);
        write(&file.0, &|f, l| f.line(l).iter().map(|v| (v - s.ire.blank) * k + blank).collect(), blank);
        write(&chroma.0, &|f, l| f.chroma_line(l).unwrap().iter().map(|v| v * k + 32768.0).collect(), 32768.0);
        let info = inspect(&file.0).unwrap();
        assert_eq!((info.spec.standard, info.spec.chroma.as_deref()), (std, Some(chroma.0.as_path())));
        let mut r = Reader::open(&info.spec, || unreachable!(), 0.0).unwrap();
        let got = read_all(&mut r);
        assert!(got.len() >= 4 && got.iter().all(|d| d.field.separate));
        let (color, dx, dy) = compare(&show(std, got.iter().map(|d| &d.field)), &show(std, source.iter()));
        println!("tbc {std:?}: {} fields, color {color:.2} dx {dx:.3} dy {dy}", got.len());
        assert!(color < 3.0 && dx.abs() < 0.1 && dy == 0, "{std:?}: {color} {dx} {dy}");
    }
}
