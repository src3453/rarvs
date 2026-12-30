//! ビデオ FM の記録・再生、プリエンファシス、DOC、TBE、TBC。
//!
//! 記録側はプリエンファシス (規格の t1/t2) の後に PAL パイロットを足し、
//! [`rarvs_fm_core::envelope`] で FM 記録・伝送路・復調を行う。
//! 色は副搬送波のまま輝度と一緒に FM に載るので、伝送路の位相が搬送波の周波数 (= 輝度) で変わると色相が回る。
//! NTSC の上側波帯 (約 13 MHz) は 4fsc の 2 倍のナイキスト周波数に近く、RF の波形で計算すると帯域制限の
//! 位相の曲がりが避けられないので、位相が直線の包絡線の計算を使う。
//! 欠陥は RF の振幅低下として与え、復調後に DOC・TBE・TBC を通す。
//!
//! FM の搬送波周波数とプリエンファシスの値は IEC 60857 / 60856 と
//! 金丸「レーザディスクの規格」による (規格本文の転載はしない)。

use crate::disc::Plan;
use crate::format::spec;
use crate::params::LdChannelParams;
use rarvs_composite::field::Field;
use rarvs_composite::raster::{self, LineInfo, Pulse};
use rarvs_composite::timing::Standard;
use rarvs_core::filter::fractional_shift;
use rarvs_core::rng::Rng;
use rarvs_fx::params::TbcParams;
use rarvs_fx::tbc::Tbc;
use rarvs_fm_core::Dropout;
use rarvs_fm_core::envelope::{Channel, TrackFm};
use rayon::prelude::*;

const STREAM_FM: u64 = 0x4C44_0006;
const TAU: f32 = std::f32::consts::TAU;
/// プリエンファシス後のクリップ (下, 上) [IRE]。副搬送波はプリエンファシスで NTSC 約 2.4 倍、PAL 約 3.6 倍になり、
/// 飽和した色では 100 IRE を大きく超える。ここで切ると彩度と輝度が落ちて色相も変わるので、
/// 100 % カラーバーが通る広さにして、異常な入力だけを止める
const CLIP_IRE: (f32, f32) = (-300.0, 400.0);
/// 補償するとき、欠陥の前後に足す長さ [サンプル]。復調後のローパスとディエンファシスの尾を隠す
const DOC_MARGIN: (f32, f32) = (6.0, 24.0);

#[derive(Clone, Copy, Debug, Default)]
pub struct SignalStats {
    pub doc_events: u32,
    pub tbe_peak_us: f32,
}

/// 1 台のプレイヤーの信号経路。TBC の状態をフィールド間で保持する。
pub struct SignalPath {
    fm: Channel,
    tbc: Tbc,
    pal: bool,
}

impl SignalPath {
    pub fn new(s: &'static Standard, p: &LdChannelParams) -> Self {
        Self {
            fm: fm_channel(s, p),
            tbc: Tbc::new(s),
            pal: s.is_pal(),
        }
    }

    /// 1 フィールドを FM 記録・再生し、DOC・TBE・TBC を掛ける。
    pub fn process(
        &mut self,
        field: &mut Field,
        plan: &Plan,
        p: &LdChannelParams,
        seed: u64,
    ) -> SignalStats {
        let s = field.std;
        let ls = s.line_samples;
        let lines = field.lines();
        let sp = spec(self.pal);

        // プリエンファシスと PAL パイロット (ラインごとに状態をリセット)
        for l in 0..lines {
            let info = raster::line_info(s, field.stream_line(l));
            let line = field.line_mut(l);
            pre_emphasis_line(line, s.fs, sp.pre_t1_s, sp.pre_t2_s);
            if self.pal {
                add_pilot(line, s, &info);
            }
            for v in line.iter_mut() {
                *v = v.clamp(CLIP_IRE.0, CLIP_IRE.1);
            }
        }

        // 欠陥をライン単位のドロップアウト (スペーシング) に変換する。
        let drops = drops_by_line(plan, lines, ls, sp.f_blank_hz);

        // FM 記録 → 伝送路 → 復調 → ディエンファシス
        let index = field.index;
        let src = std::mem::take(&mut field.data);
        field.data.resize(src.len(), 0.0);
        field
            .data
            .par_chunks_mut(ls)
            .enumerate()
            .for_each(|(l, out)| {
                let line = &src[l * ls..(l + 1) * ls];
                let mut rng = Rng::derive(seed, index, l as u64, STREAM_FM);
                self.fm
                    .process(line, 1.0, 0.0, &drops[l], &mut rng, out);
                de_emphasis_line(out, s.fs, sp.pre_t1_s, sp.pre_t2_s);
            });
        let mut stats = SignalStats {
            doc_events: 0,
            tbe_peak_us: plan.tbe_peak_us,
        };

        // DOC: RF がしきい値以上に落ちた区間を、副搬送波の位相が揃う前のラインで置き換える
        // (NTSC の 1 ライン前は位相が逆で、補色の筋になる)。
        if p.doc {
            let back = s.chroma_repeat_lines();
            for e in &plan.events {
                if e.gain <= 0.0 || -20.0 * e.gain.log10() < p.doc_threshold_db {
                    continue;
                }
                let a = (e.start - DOC_MARGIN.0).max(0.0);
                let b = (e.start + e.len + DOC_MARGIN.1).min(field.data.len() as f32);
                if b <= a {
                    continue;
                }
                let mut hit = false;
                let mut line = (a as usize / ls).min(lines - 1);
                while line < lines {
                    let base = line * ls;
                    if base as f32 >= b {
                        break;
                    }
                    let lo = a.max(base as f32) as usize;
                    let hi = b.min((base + ls) as f32) as usize;
                    if hi > lo && line >= back {
                        let src = lo - back * ls;
                        let n = hi - lo;
                        field.data.copy_within(src..src + n, base + (lo - base));
                        hit = true;
                    }
                    line += 1;
                }
                if hit {
                    stats.doc_events += 1;
                }
            }
        }

        // TBE: ラインごとに時間軸をずらす。
        // TBC 有効時はライン TBC のメモリが前後の余裕を含んで誤差を吸収するものとして扱い、
        // 画素には掛けない (1 ライン長のバッファで大きくずらすと端の画素が欠けるため)。
        // TBC オフ時だけ、そのまま画素を揺らして見せる。
        if !p.tbc {
            let mut tmp = vec![0.0f32; ls];
            for l in 0..lines {
                let shift = plan.tbe.get(l).copied().unwrap_or(0.0);
                if shift.abs() < 1e-4 {
                    continue;
                }
                let src = &field.data[l * ls..(l + 1) * ls];
                fractional_shift(src, &mut tmp[..ls], shift, s.ire.blank);
                field.data[l * ls..(l + 1) * ls].copy_from_slice(&tmp[..ls]);
            }
        }

        // TBC (プレイヤーのライン TBC)
        if p.tbc {
            let tbc = TbcParams {
                enabled: true,
                window_samples: p.tbc_window_us.max(0.0) * 1e-6 * s.fs,
                gate_samples: 8.0,
                reacquire_lines: 3,
                residual_samples: 0.05,
                bits: 8,
                regenerate_sync: true,
                ..TbcParams::default()
            };
            self.tbc.process(field, &tbc, seed);
        }
        stats
    }
}

fn fm_channel(s: &Standard, p: &LdChannelParams) -> Channel {
    let sp = spec(s.is_pal());
    let response = if p.response_mhz > 0.0 {
        p.response_mhz * 1e6
    } else {
        sp.response_hz
    };
    Channel::new(TrackFm {
        fs: s.fs,
        level: (s.ire.sync, s.ire.white),
        fm_hz: (sp.f_sync_hz, sp.f_white_hz),
        channel_bw_hz: sp.f_white_hz + response,
        post_bw_hz: response,
        noise: 10f32.powf(-p.cnr_db / 20.0),
        rf_gain: 1.0,
        writing_speed: 1.0,
        extra_spacing: 0.0,
    })
}

/// プリエンファシス `H(s) = (1 + s t1) / (1 + s t2)` のバイリニア変換。
fn emphasis(line: &mut [f32], fs: f32, t1: f32, t2: f32) {
    let k = 2.0 * fs;
    let b0 = 1.0 + k * t1;
    let b1 = 1.0 - k * t1;
    let a0 = 1.0 + k * t2;
    let a1 = 1.0 - k * t2;
    let (mut px, mut py) = (0.0f32, 0.0f32);
    for v in line.iter_mut() {
        let x = *v;
        let y = (b0 * x + b1 * px - a1 * py) / a0;
        px = x;
        py = y;
        *v = y;
    }
}

pub fn pre_emphasis_line(line: &mut [f32], fs: f32, t1: f32, t2: f32) {
    emphasis(line, fs, t1, t2);
}

pub fn de_emphasis_line(line: &mut [f32], fs: f32, t1: f32, t2: f32) {
    emphasis(line, fs, t2, t1);
}

/// PAL パイロット (3.75 MHz) を同期パルスに重畳する。
/// 開始は同期の立ち下がりから 0.5 µs、HSync / Broad は 13.5 周期、等化パルスは 6 周期。
/// p-p はブランク→ホワイトの 6/7。
fn add_pilot(line: &mut [f32], s: &Standard, info: &LineInfo) {
    let pp = 6.0 / 7.0 * (s.ire.white - s.ire.blank);
    let amp = pp * 0.5;
    let period = 1.0 / 3.75e6 * s.fs;
    let pulses = raster::sync_pulses(s, info.halves, s.sync_end as f32);
    for (k, &(a, b, _)) in pulses.iter().enumerate() {
        if b <= a {
            continue;
        }
        let cycles = if info.halves[k] == Pulse::Equalizing {
            6.0
        } else {
            13.5
        };
        let start = a + 0.5e-6 * s.fs;
        let n = (cycles * period) as usize;
        for i in 0..n {
            let idx = (start.round() as usize) + i;
            if idx < line.len() {
                let t = i as f32 / s.fs;
                line[idx] += amp * (TAU * 3.75e6 * t).cos();
            }
        }
    }
}

fn drops_by_line(plan: &Plan, lines: usize, ls: usize, f_blank: f32) -> Vec<Vec<Dropout>> {
    let mut out = vec![Vec::new(); lines];
    for e in &plan.events {
        if e.gain <= 0.0 || e.gain >= 0.999 {
            continue;
        }
        let spacing = -e.gain.ln() / (TAU * f_blank);
        let a = e.start.max(0.0);
        let b = (e.start + e.len).min((lines * ls) as f32);
        let mut line = (a as usize / ls).min(lines - 1);
        while line < lines {
            let base = line * ls;
            if base as f32 >= b {
                break;
            }
            let lo = a.max(base as f32) as usize - base;
            let hi = b.min((base + ls) as f32) as usize - base;
            if hi > lo {
                out[line].push((lo, hi, spacing));
            }
            line += 1;
        }
    }
    for drops in out.iter_mut() {
        drops.sort_by_key(|d| d.0);
        let mut merged: Vec<Dropout> = Vec::with_capacity(drops.len());
        for d in drops.drain(..) {
            if let Some(last) = merged.last_mut()
                && d.0 <= last.1
            {
                last.1 = last.1.max(d.1);
                last.2 = last.2.max(d.2);
                continue;
            }
            merged.push(d);
        }
        *drops = merged;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::LdChannelParams;
    use rarvs_composite::timing::NTSC;
    use rarvs_core::sync::find_sync_edge;

    fn flat_field(v: f32) -> Field {
        let mut f = Field::new(&NTSC);
        f.data.fill(v);
        f
    }

    #[test]
    fn clean_flat_field() {
        let mut f = flat_field(50.0);
        let p = LdChannelParams {
            tbc: false,
            doc: false,
            cnr_db: 60.0,
            ..Default::default()
        };
        let plan = Plan {
            events: vec![],
            tbe: vec![0.0; NTSC.raster_lines],
            tbe_peak_us: 0.0,
            radius_mm: 55.0,
        };
        let mut sig = SignalPath::new(&NTSC, &p);
        sig.process(&mut f, &plan, &p, 1);
        let (a, b) = (NTSC.active_start, NTSC.active_end());
        let mut sum = 0.0;
        let mut n = 0;
        for l in 0..NTSC.raster_lines {
            for &x in &f.line(l)[a..b] {
                sum += x;
                n += 1;
            }
        }
        let mean = sum / n as f32;
        assert!((mean - 50.0).abs() < 2.0, "{mean}");
    }

    #[test]
    fn noise_scales_with_cnr() {
        let process = |cnr: f32| {
            let mut f = flat_field(50.0);
            let p = LdChannelParams {
                tbc: false,
                doc: false,
                cnr_db: cnr,
                ..Default::default()
            };
            let plan = Plan {
                events: vec![],
                tbe: vec![0.0; NTSC.raster_lines],
                tbe_peak_us: 0.0,
                radius_mm: 55.0,
            };
            let mut sig = SignalPath::new(&NTSC, &p);
            sig.process(&mut f, &plan, &p, 2);
            let (a, b) = (NTSC.active_start, NTSC.active_end());
            let mut s = 0.0;
            let mut n = 0;
            for l in 40..200 {
                for &x in &f.line(l)[a..b] {
                    s += (x - 50.0) * (x - 50.0);
                    n += 1;
                }
            }
            (s / n as f32).sqrt()
        };
        assert!(process(50.0) < process(20.0));
    }

    #[test]
    fn doc_replaces_line() {
        let run = |doc: bool| {
            let mut f = flat_field(50.0);
            let p = LdChannelParams {
                tbc: false,
                doc,
                cnr_db: 18.0,
                doc_threshold_db: 8.0,
                ..Default::default()
            };
            let ls = NTSC.line_samples;
            let line = 100.0;
            let plan = Plan {
                events: vec![crate::disc::Event {
                    start: (line as usize * ls) as f32,
                    len: ls as f32 * 0.8,
                    gain: 0.01,
                    servo: 0.0,
                }],
                tbe: vec![0.0; NTSC.raster_lines],
                tbe_peak_us: 0.0,
                radius_mm: 55.0,
            };
            let mut sig = SignalPath::new(&NTSC, &p);
            let stats = sig.process(&mut f, &plan, &p, 3);
            let (a, b) = (NTSC.active_start, NTSC.active_end());
            let mut s = 0.0;
            for &x in &f.line(line as usize)[a..b] {
                s += (x - 50.0) * (x - 50.0);
            }
            ((s / (b - a) as f32).sqrt(), stats.doc_events)
        };
        let (off, _) = run(false);
        let (on, events) = run(true);
        assert!(events > 0);
        assert!(on < off * 0.5, "on {on} off {off}");
    }

    /// 補償した区間の副搬送波の位相は、置き換える前と同じ (縦に一様な色の画では元の信号に戻る)
    #[test]
    fn doc_keeps_the_subcarrier_phase() {
        use rarvs_composite::encoder::encode_field_full;
        use rarvs_composite::params::{EncoderParams, SignalParams, VbiParams};
        use rarvs_composite::timing::PAL;
        use rarvs_core::video::VideoFrame;
        for s in [&NTSC, &PAL] {
            let (w, h) = s.image_size();
            let mut input = VideoFrame::new(w, h);
            input.data.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(&[0.7, 0.2, 0.2]));
            let vbi = VbiParams { enabled: false, ..Default::default() };
            let line = s.active_raster_index(0) + 60;
            let (a, b) = (s.active_start + 200, s.active_start + 400);
            let run = |gain: f32| {
                let mut f = Field::new(s);
                encode_field_full(&input, &mut f, &EncoderParams::default(), &SignalParams::default(), &vbi, 1);
                let p = LdChannelParams { tbc: false, cnr_db: 90.0, ..Default::default() };
                let plan = Plan {
                    events: vec![crate::disc::Event {
                        start: (line * s.line_samples + a) as f32,
                        len: (b - a) as f32,
                        gain,
                        servo: 0.0,
                    }],
                    tbe: vec![0.0; s.raster_lines],
                    tbe_peak_us: 0.0,
                    radius_mm: 55.0,
                };
                SignalPath::new(s, &p).process(&mut f, &plan, &p, 1);
                f.line(line)[a - 20..b + 40].to_vec()
            };
            let (clean, repaired) = (run(1.0), run(0.01));
            let worst = clean.iter().zip(&repaired).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
            assert!(worst < 3.0, "{:?}: {worst} IRE", s.kind);
        }
    }

    #[test]
    fn pal_pilot_amplitude() {
        use rarvs_composite::timing::PAL;
        let info = raster::line_info(&PAL, PAL.stream_line(10, 0, 0));
        let mut line = vec![0.0f32; PAL.line_samples];
        add_pilot(&mut line, &PAL, &info);
        let start = (0.5e-6 * PAL.fs) as usize;
        let n = (13.5 * 1.0 / 3.75e6 * PAL.fs) as usize;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..n {
            let x = line[start + i];
            let ph = TAU * 3.75e6 * i as f32 / PAL.fs;
            re += x * ph.cos();
            im += x * ph.sin();
        }
        let amp = (re * re + im * im).sqrt() * 2.0 / n as f32;
        let expect = 6.0 / 7.0 * (PAL.ire.white - PAL.ire.blank) * 0.5;
        assert!((amp - expect).abs() < expect * 0.10, "{amp} {expect}");
    }

    #[test]
    fn tbc_reduces_tbe() {
        let make = || {
            let mut f = Field::new(&NTSC);
            for l in 0..NTSC.raster_lines {
                let info = raster::line_info(&NTSC, f.stream_line(l));
                raster::render_blanking(&NTSC, &info, f.line_mut(l));
            }
            f
        };
        let plan = Plan {
            events: vec![],
            tbe: (0..NTSC.raster_lines)
                .map(|l| 60.0 * (l as f32 * 0.13).sin())
                .collect(),
            tbe_peak_us: 4.0,
            radius_mm: 55.0,
        };
        let spread = |tbc: bool| {
            let mut f = make();
            let p = LdChannelParams {
                tbc,
                doc: false,
                cnr_db: 60.0,
                ..Default::default()
            };
            let mut sig = SignalPath::new(&NTSC, &p);
            sig.process(&mut f, &plan, &p, 4);
            let e: Vec<f32> = (40..200)
                .filter_map(|l| find_sync_edge(f.line(l), &NTSC))
                .collect();
            let mean = e.iter().sum::<f32>() / e.len() as f32;
            (e.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / e.len() as f32).sqrt()
        };
        let off = spread(false);
        let on = spread(true);
        assert!(on < 1.0, "on {on} off {off}");
    }
}
