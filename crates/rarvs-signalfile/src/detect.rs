//! ファイルの調査と、信号の種類の推定。

use crate::dsp::Track;
use crate::pcm::convert;
use crate::stream::{StreamDecoder, nominal_fs};
use crate::tbc::{companion_chroma, field_bytes, sidecar};
use crate::{FlacInfo, Levels, Pcm, SampleFormat, SignalKind, SignalSpec, flac_info, rf_presets, sync};
use rarvs_core::timing::{NTSC, PAL, Standard, TvStandard};
use rayon::prelude::*;
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// ファイルを開かずに分かること
#[derive(Clone, Debug, Serialize)]
pub struct FileInfo {
    pub bytes: u64,
    pub flac: Option<FlacInfo>,
    /// 読み方の初期値
    pub spec: SignalSpec,
}

/// 推定した読み方と、その確からしさ (同期を見つけたラインの割合)
#[derive(Clone, Debug, Serialize)]
pub struct Guess {
    pub spec: SignalSpec,
    pub score: f32,
}

/// よく使われる標本化周波数 [Hz]
fn common_rates() -> [f64; 9] {
    let (n, p) = (nominal_fs(&NTSC), nominal_fs(&PAL));
    [2.0 * n, 40e6, n, 2.0 * p, p, 20e6, 16e6, 28.8e6, 32e6]
}

/// 拡張子とヘッダーから、読み方の初期値を決める
pub fn inspect(path: &Path) -> Result<FileInfo, String> {
    let bytes = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if bytes == 0 {
        return Err("ファイルが空です".into());
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut spec = SignalSpec {
        path: path.to_path_buf(),
        kind: SignalKind::Composite,
        standard: TvStandard::Ntsc,
        sample: SampleFormat::S8,
        sample_rate: common_rates()[0],
        channels: 1,
        channel: 0,
        invert: false,
        levels: Levels::Auto,
        rf: rf_presets()[0].rf,
        chroma: None,
        through_tape: false,
    };
    let mut flac = None;
    if ext == "tbc" {
        spec.kind = SignalKind::Tbc;
        spec.sample = SampleFormat::U16;
        spec.chroma = companion_chroma(path);
        let pal = sidecar(path).and_then(|s| s.pal).unwrap_or_else(|| {
            // JSON がなければ、フィールドの大きさで割り切れるほう
            bytes % field_bytes(&NTSC) != 0 && bytes % field_bytes(&PAL) == 0
        });
        if pal {
            spec.standard = TvStandard::Pal;
        }
    } else if let Ok(info) = flac_info(path) {
        spec.sample = SampleFormat::Flac;
        spec.channels = info.channels;
        spec.kind = SignalKind::Rf;
        // FLAC は 655 kHz までしか書けないので、実際の 1/1000 を書く習慣がある
        spec.sample_rate = [info.rate as f64 * 1e3, info.rate as f64].into_iter().find(|r| (8e6..=200e6).contains(r)).unwrap_or(40e6);
        flac = Some(info);
    } else {
        spec.sample = match ext.as_str() {
            "u8" | "r8" => SampleFormat::U8,
            "s16" | "s16le" | "i16" => SampleFormat::S16,
            "u16" | "u16le" | "r16" => SampleFormat::U16,
            "lds" => SampleFormat::Packed10,
            _ => SampleFormat::S8,
        };
        if spec.sample == SampleFormat::Packed10 {
            spec.kind = SignalKind::Rf;
            spec.sample_rate = 40e6;
        } else if spec.sample.bytes() == 2 {
            spec.sample_rate = common_rates()[2];
        }
    }
    Ok(FileInfo { bytes, flac, spec })
}

/// 試し読みするフィールド数
const TRIAL_FIELDS: usize = 3;

/// 中身を試しに復号して、読み方を推定する。`pcm` は読み方から標本の取り出し方を作る
pub fn guess(info: &FileInfo, pcm: impl Fn(&SignalSpec) -> Result<Pcm, String> + Sync) -> Result<Option<Guess>, String> {
    let mut spec = info.spec.clone();
    if spec.kind == SignalKind::Tbc {
        return Ok(Some(Guess { spec, score: 1.0 }));
    }
    if !matches!(spec.sample, SampleFormat::Flac | SampleFormat::Packed10) {
        spec.sample = sample_format(&spec, info.bytes)?;
    }
    // 頭には無信号やディスクが回り出すまでの区間が入りやすいので、少し後から読む。
    // 読めなければ (その位置が無信号、または途中で切れたファイル)、ほかの位置でも試す
    let mut best: Option<Guess> = None;
    for part in [0.2, 0.5, 0.05, 0.0] {
        let g = guess_at(&spec, info, &pcm, part)?;
        if g.as_ref().map_or(0.0, |g| g.score) > best.as_ref().map_or(0.0, |g| g.score) {
            best = g;
        }
        if best.as_ref().is_some_and(|g| g.score > 0.8) {
            break;
        }
    }
    Ok(best.filter(|g| g.score > 0.4))
}

/// ファイルの `part` (0〜1) の位置で推定する
fn guess_at(
    spec: &SignalSpec,
    info: &FileInfo,
    pcm: &(impl Fn(&SignalSpec) -> Result<Pcm, String> + Sync),
    part: f64,
) -> Result<Option<Guess>, String> {
    let total = pcm(spec)?.total;
    let at = |rate: f64| total.map_or(0.0, |t| (t as f64 / rate * part).min(100.0 * part));

    // --- コンポジットとして: ライン周期の標本数から、標本化周波数が決まる ---
    let raw = {
        let from = total.map_or(0, |t| (t as f64 * part).min(2e9 * part) as u64);
        let mut data = Vec::new();
        pcm(spec)?.reader(from)?.read(4_000_000, &mut data)?;
        Track { start: 0, data }
    };
    let mut trials: Vec<SignalSpec> = Vec::new();
    let hits: Vec<SignalSpec> = [&NTSC, &PAL]
        .into_par_iter()
        .flat_map_iter(|s: &'static Standard| common_rates().into_iter().map(move |r| (s, r)))
        .flat_map_iter(|(s, r)| [false, true].into_iter().map(move |i| (s, r, i)))
        .filter_map(|(s, rate, invert)| {
            let n = ((3.3 / s.field_rate as f64 * rate) as usize).min(raw.data.len());
            let sign = if invert { -1.0 } else { 1.0 };
            let part = Track { start: 0, data: raw.data[..n].iter().map(|v| v * sign).collect() };
            let nominal = rate * s.line_samples as f64 / nominal_fs(s);
            let (_, h, count) = sync::estimate_levels(&part, rate, nominal)?;
            // 周期が 0.4 % 以内で合う候補だけを残す (NTSC と PAL は 0.7 % 違う)
            ((h / nominal - 1.0).abs() < 0.004 && count > 200)
                .then(|| SignalSpec { kind: SignalKind::Composite, standard: s.kind, sample_rate: rate, invert, ..spec.clone() })
        })
        .collect();
    trials.extend(hits);

    // --- RF として: 媒体と標本化周波数の組をすべて試す ---
    let rates: Vec<f64> = if info.flac.is_some_and(|f| f.rate >= 8000 && !matches!(f.rate, 44_100 | 48_000 | 88_200 | 96_000 | 192_000)) {
        vec![spec.sample_rate]
    } else {
        common_rates().into_iter().filter(|r| *r >= 20e6).collect()
    };
    for rate in rates {
        for p in rf_presets() {
            trials.push(SignalSpec { kind: SignalKind::Rf, standard: p.standard, sample_rate: rate, rf: p.rf, invert: false, ..spec.clone() });
        }
    }
    Ok(trials
        .into_par_iter()
        .filter_map(|t| {
            let score = trial(&t, pcm(&t).ok()?, at(t.sample_rate))?;
            Some(Guess { spec: t, score })
        })
        .max_by(|a, b| a.score.total_cmp(&b.score)))
}

/// 数フィールド復号して、読めた度合いを返す
fn trial(spec: &SignalSpec, pcm: Pcm, seconds: f64) -> Option<f32> {
    let mut d = StreamDecoder::open(spec, pcm, seconds).ok()?;
    let mut score = 0.0;
    // ディスクの回転は、始めのうちや線速度一定の盤では数 % ふらつく
    let tolerance = if spec.kind == SignalKind::Rf && spec.rf.color_under_khz == 0.0 { 0.03 } else { 0.004 };
    for _ in 0..TRIAL_FIELDS {
        let q = d.next_field().ok()??.quality;
        let rate = (q.measured_rate / spec.sample_rate - 1.0).abs();
        if rate < tolerance {
            // 垂直同期のない信号も、ほかに合うものがなければ選べるようにする
            score += q.lines * (0.8 + 0.2 * q.burst) * if q.vsync { 1.0 } else { 0.5 };
        }
    }
    score /= TRIAL_FIELDS as f32;
    if spec.kind == SignalKind::Rf {
        // 媒体が違っても同期は見えるので、測った搬送波が規格の値に近いほど高くする
        let (sync, blank) = d.carriers_mhz();
        let s = spec.standard.spec();
        let want = spec.rf.sync_mhz + (spec.rf.white_mhz - spec.rf.sync_mhz) * -s.ire.sync / (s.ire.white - s.ire.sync);
        let miss = (sync - spec.rf.sync_mhz).abs() + (blank - want).abs();
        score *= 1.0 / (1.0 + (miss / 0.3).powi(2));
    }
    Some(score)
}

/// 標本の並びが一番なめらかになる形式を選ぶ。16 bit は、上位バイトだけが滑らかなことで見分ける
fn sample_format(spec: &SignalSpec, bytes: u64) -> Result<SampleFormat, String> {
    let ext = spec.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut f = File::open(&spec.path).map_err(|e| format!("{}: {e}", spec.path.display()))?;
    f.seek(SeekFrom::Start(bytes / 5 / 2 * 2)).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    f.take(1 << 20).read_to_end(&mut data).map_err(|e| e.to_string())?;
    let roughness = |format: SampleFormat| {
        let mut x = Vec::new();
        convert(format, data.chunks_exact(format.bytes()), &mut x);
        let n = x.len().max(2) as f32;
        let mean = x.iter().sum::<f32>() / n;
        let var = x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n;
        // 1 本おきの差は、副搬送波や搬送波が高くても小さくならないので、2 つの間隔の小さいほうを見る
        let step = |d: usize| x.windows(d + 1).map(|w| (w[d] - w[0]).powi(2)).sum::<f32>() / n;
        step(1).min(step(2)).min(step(4)) / var.max(1e-9)
    };
    let known = !matches!(ext.as_str(), "" | "raw" | "bin" | "dat" | "cvbs" | "rf");
    let width = spec.sample.bytes();
    let formats: &[SampleFormat] = match (known, width) {
        (true, 1) => &[SampleFormat::S8, SampleFormat::U8],
        (true, _) => &[SampleFormat::S16, SampleFormat::U16],
        _ => &[SampleFormat::S8, SampleFormat::U8, SampleFormat::S16, SampleFormat::U16],
    };
    Ok(formats.iter().copied().min_by(|a, b| roughness(*a).total_cmp(&roughness(*b))).unwrap_or(spec.sample))
}
