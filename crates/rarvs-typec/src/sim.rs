//! 1 フィールドのコンポジット信号の記録 → テープ → 再生。
//!
//! 1. 記録: 帯域制限 → エンファシス → FM ([`rarvs_tape::envelope`])。副搬送波も同じ搬送波に乗る
//! 2. テープ: RF レベル・スペーシング・ドロップアウト・雑音
//! 3. 再生: 復調 → ディエンファシス → 時間軸のずれと TBC → ドロップアウト補償 → 帰線区間の作り直し

use crate::params::TypeCParams;
use rarvs_composite::field::Field;
use rarvs_core::filter::Biquad;
use rarvs_core::raster;
use rarvs_core::rng::Rng;
use rarvs_core::sync::find_sync_edge;
use rarvs_core::timing::{MAX_LINE_SAMPLES, Standard};
use rarvs_tape::defects::{DefectConfig, DefectTimeline};
use rarvs_tape::doc::{self, Doc, Fill};
use rarvs_tape::envelope::{Channel, TrackFm, convolve, lowpass, settled};
use rarvs_tape::spacing_loss;
use rayon::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const STREAM_FM: u64 = 0x5443_0001;
const STREAM_TIME: u64 = 0x5443_0002;

/// テープがドラムに巻かれている角度 [度]。残りの区間は映像ヘッドでは記録できない
const WRAP_DEG: f32 = 346.0;
/// 帯域制限を設定値よりどれだけ広く取るか (記録・再生の両方で掛かるので、全体で設定値がほぼ -3 dB になる)
const FILTER_MARGIN: f32 = 1.12;
const FIR_TAPS: usize = 63;
/// 時間軸を動かす補間の片側のタップ数と、1 サンプルを分ける数
const SHIFT_HALF: usize = 8;
const SHIFT_PHASES: usize = 512;
/// バーストで時間軸を測るのに要る振幅 [IRE]
const MIN_BURST: f32 = 5.0;

/// テープと走行系の設定 (呼び出し側の共通のテープ設定から作る)
#[derive(Clone)]
pub struct TapeConfig {
    /// FM 搬送波 [Hz]: シンクチップ、白
    pub fm_hz: [f32; 2],
    /// コンポジット信号の帯域 [Hz]
    pub bw_hz: f32,
    /// 再生伝送路の帯域 [Hz]
    pub channel_bw_hz: f32,
    /// RF ノイズ (搬送波振幅 1 に対する、伝送路の帯域内の rms)
    pub noise: f32,
    pub emphasis_db: f32,
    pub emphasis_hz: f32,
    /// エンファシス後のクリップ [IRE]。シンクチップの下も同じ幅で切る
    pub white_clip_ire: f32,
    pub writing_speed: f32,
    /// 再生 EQ が想定していないスペーシング [m]
    pub extra_spacing: f32,
    /// 磁性体を通った搬送波の基本波の振幅 (標準の記録で 1)
    pub rf_gain: f32,
    pub defects: DefectConfig,
    pub doc: bool,
    pub doc_threshold_db: f32,
    /// トラッキングずれ・特殊再生のノイズバーの補償 (None = しない)
    pub noise_bars: Option<Doc>,
    /// 補償で埋める灰色の明るさ [IRE]
    pub gray_ire: f32,
    /// ジッタ (rms) [サンプル] とライン間の相関、ワウ [サンプル, Hz]、画面上部のスキュー [サンプル]
    pub jitter: f32,
    pub jitter_correlation: f32,
    pub wow: f32,
    pub wow_hz: f32,
    pub skew: f32,
}

/// 1 デッキぶんの状態
pub struct TypeCSim {
    std: &'static Standard,
    defects: DefectTimeline,
    jitter_state: f32,
    /// 前のフィールドから引き継ぐ TBC の補正量 [サンプル]
    held: f32,
    play: Vec<f32>,
    /// `[位相][タップ]` の補間係数
    kernel: Vec<[f32; 2 * SHIFT_HALF]>,
}

impl TypeCSim {
    pub fn new(std: &'static Standard) -> Self {
        Self {
            std,
            defects: DefectTimeline::new(std.raster_lines),
            jitter_state: 0.0,
            held: 0.0,
            play: vec![0.0; std.raster_lines * std.line_samples],
            kernel: shift_kernel(),
        }
    }

    /// 特殊再生・トラッキングによるラスタのラインごとの RF レベル (空 = 通常再生)。次の [`Self::process`] で使う
    pub fn set_rf(&mut self, rf: &[f32]) {
        self.defects.scan_rf.clear();
        self.defects.scan_rf.extend_from_slice(rf);
    }

    /// 特殊再生で各ラインに読むトラックと、その何ライン目か (空 = 通常再生)。次の [`Self::process`] で使う
    pub fn set_tracks(&mut self, tracks: &[Option<(i64, usize)>]) {
        self.defects.scan_tracks.clear();
        self.defects.scan_tracks.extend_from_slice(tracks);
    }

    /// コンポジット信号 1 フィールドを記録・再生する。
    /// `extra_time` はラスタのラインごとの追加の時間軸のずれ [サンプル] (特殊再生のスキュー。空ならなし)
    pub fn process(&mut self, field: &mut Field, c: &TapeConfig, p: &TypeCParams, extra_time: &[f32], seed: u64) {
        assert!(std::ptr::eq(field.std, self.std) && !field.separate);
        self.defects.step(&c.defects, seed, field.index, field.parity);
        self.tape(field, c, seed);
        let time = self.time_base(field.index, c, extra_time, seed);
        self.correct(field, p, &time, seed);
        self.conceal(field, c, seed);
        self.blanking(field, p);
    }

    /// FM の記録・再生。復調した信号を `play` に書く (時間軸はまだ動かさない)
    fn tape(&mut self, field: &Field, c: &TapeConfig, seed: u64) {
        let s = self.std;
        let lv = s.ire;
        let fir = lowpass(FIR_TAPS, c.bw_hz * FILTER_MARGIN, s.fs);
        let channel = Channel::new(TrackFm {
            fs: s.fs,
            level: (lv.sync, lv.white),
            fm_hz: (c.fm_hz[0], c.fm_hz[1]),
            channel_bw_hz: c.channel_bw_hz,
            post_bw_hz: c.bw_hz * FILTER_MARGIN,
            noise: c.noise,
            rf_gain: c.rf_gain,
            writing_speed: c.writing_speed,
            extra_spacing: c.extra_spacing,
        });
        let clip = c.white_clip_ire.max(lv.white);
        let clip = (lv.sync - (clip - lv.white), clip);
        let pre = settled(Biquad::high_shelf_at(c.emphasis_hz, c.emphasis_db, s.fs), lv.sync);
        let de = settled(Biquad::high_shelf_at(c.emphasis_hz, -c.emphasis_db, s.fs), lv.sync);
        let d = &self.defects;
        self.play.par_chunks_mut(s.line_samples).enumerate().for_each(|(l, out)| {
            let mut rec = [0f32; MAX_LINE_SAMPLES];
            let rec = &mut rec[..s.line_samples];
            convolve(&fir, field.line(l), rec);
            let mut f = pre;
            rec.iter_mut().for_each(|v| *v = f.process(*v).clamp(clip.0, clip.1));
            let mut rng = Rng::derive(seed, field.index, l as u64, STREAM_FM);
            channel.process(rec, d.rf_track[l], d.line_spacing[l], &d.drops[l], &mut rng, out);
            let mut f = de;
            out.iter_mut().for_each(|v| *v = f.process(*v));
        });
    }

    /// 時間軸のずれ [サンプル]。`l` 番目はライン `l` の頭の値 (最後のラインの終わりまで 1 つ多い)
    fn time_base(&mut self, index: u64, c: &TapeConfig, extra: &[f32], seed: u64) -> Vec<f32> {
        let s = self.std;
        let mut rng = Rng::derive(seed, index, 0, STREAM_TIME);
        let rho = c.jitter_correlation.clamp(0.0, 0.999);
        let innov = c.jitter.max(0.0) * (1.0 - rho * rho).sqrt();
        (0..=s.raster_lines)
            .map(|l| {
                self.jitter_state = rho * self.jitter_state + innov * rng.normal();
                let t = index as f32 / s.field_rate + l as f32 * s.line_time();
                self.jitter_state
                    + c.wow * (TAU * c.wow_hz * t).sin()
                    + c.skew * (-(l as f32) / 10.0).exp()
                    + extra.get(l.min(s.raster_lines - 1)).copied().unwrap_or(0.0)
            })
            .collect()
    }

    /// 時間軸のずれを掛け、TBC で直した信号を `field` に書く。
    ///
    /// 同期・バーストは時間軸を動かす前の信号で測り、雑音による測定の誤差だけを取り出す (真のずれは分かっている)。
    /// 基準は記録した信号の同期とバースト
    fn correct(&mut self, field: &mut Field, p: &TypeCParams, time: &[f32], seed: u64) {
        let s = self.std;
        let ls = s.line_samples;
        let errors: Vec<Option<f32>> = {
            let field = &*field;
            let drops = &self.defects.drops;
            self.play
                .par_chunks(ls)
                .enumerate()
                .map(|(l, line)| {
                    // 同期・バーストに掛かるドロップアウトのあるラインは測定に使わない
                    let hit = drops[l].iter().any(|&(a, _, _)| a < s.burst_end + 8);
                    (!hit).then(|| timing_error(s, line, field.line(l))).flatten()
                })
                .collect()
        };
        let range = p.tbc_range_us.max(0.0) * 1e-6 * s.fs;
        let mut held = self.held;
        // 補正量も時間軸と同じくラインの頭の値で持つ
        let mut fix: Vec<f32> = errors
            .iter()
            .enumerate()
            .map(|(l, e)| {
                let mut rng = Rng::derive(seed, field.index, l as u64, STREAM_TIME + 1);
                let residual = p.residual_ns.max(0.0) * 1e-9 * s.fs * rng.normal();
                // 同期を見失ったラインは前のラインの補正量を保つ
                if let Some(e) = e {
                    held = time[l] + e + residual;
                }
                held.clamp(-range, range)
            })
            .collect();
        self.held = held;
        // フィールドの最後のラインは次のラインの頭を測れないので、前のラインの傾きを延ばす
        fix.push(2.0 * fix[s.raster_lines - 1] - fix[s.raster_lines - 2]);
        // ずれの大きさによらず補間のタップを 1 回だけ通す
        let kernel = &self.kernel;
        let play = &self.play;
        let blank = s.ire.blank;
        field.data.par_chunks_mut(ls).enumerate().for_each(|(l, out)| {
            let (a, slope) = (time[l], time[l + 1] - time[l]);
            let (fa, fs) = match (p.tbc, p.velocity_comp) {
                (false, _) => (0.0, 0.0),
                (true, false) => (fix[l], 0.0),
                (true, true) => (fix[l], fix[l + 1] - fix[l]),
            };
            shift_line(kernel, &play[l * ls..(l + 1) * ls], out, a - fa, (slope - fs) / ls as f32, blank);
        });
    }

    /// ドロップアウト補償: 副搬送波の位相 (PAL はバーストの向きも) が合うラインの内容で埋める
    fn conceal(&self, field: &mut Field, c: &TapeConfig, seed: u64) {
        if !c.doc {
            return;
        }
        let s = self.std;
        let ls = s.line_samples;
        let back = doc_lines(s);
        let center = 0.5 * (c.fm_hz[0] + c.fm_hz[1]);
        let first = s.active_raster_index(field.parity);
        let bars = c.noise_bars.map_or_else(Vec::new, |d| {
            let lines = first..first + s.field_lines;
            let lost = doc::envelope_drops(&self.defects.rf_level, lines.clone(), ls, c.doc_threshold_db, seed, field.index);
            let picture = s.active_start..s.active_start + s.active_width;
            d.plan(&doc::merge(lost), lines.end * ls, ls, first * ls..(first + back) * ls, picture)
        });
        let mut bars = bars.iter().peekable();
        for l in back..s.raster_lines {
            for &(a, b, depth) in &self.defects.drops[l] {
                let rf = self.defects.rf_level[l] * spacing_loss(center, c.writing_speed, depth);
                if -20.0 * rf.max(1e-9).log10() < c.doc_threshold_db {
                    continue;
                }
                // ディエンファシスの尾を引くので、後ろは少し長めに置き換える
                let (a, b) = (a.saturating_sub(6), (b + 36).min(ls));
                field.data.copy_within((l - back) * ls + a..(l - back) * ls + b, l * ls + a);
            }
            // ノイズバー: 元のラインは補償した後のものなので、同じ画が縦に続く
            while let Some(d) = bars.next_if(|d| d.line == l) {
                let at = l * ls + d.start..l * ls + d.end;
                match d.fill {
                    Fill::Previous => field.data.copy_within(at.start - back * ls..at.end - back * ls, at.start),
                    Fill::Gray => field.data[at].fill(c.gray_ire),
                    Fill::Raw => {}
                }
            }
        }
    }

    /// 映像ヘッドが記録できない区間を作り直し、TBC を通すときは全ラインの同期・ブランキングも作り直す
    fn blanking(&self, field: &mut Field, p: &TypeCParams) {
        let s = self.std;
        for l in 0..s.raster_lines {
            let stream = field.stream_line(l);
            let info = raster::line_info(s, stream);
            let lost = !p.sync_head && in_gap(s, s.line_number(stream).1);
            if !lost && !(p.tbc && info.has_hsync()) {
                continue;
            }
            let mut ideal = [0f32; MAX_LINE_SAMPLES];
            let ideal = &mut ideal[..s.line_samples];
            raster::render_blanking(s, &info, ideal);
            let out = field.line_mut(l);
            if lost {
                out.copy_from_slice(ideal);
            } else {
                // バーストはテープから読んだものを残す
                out[..s.burst_start].copy_from_slice(&ideal[..s.burst_start]);
                out[s.burst_end..s.active_start].copy_from_slice(&ideal[s.burst_end..s.active_start]);
            }
        }
    }
}

/// フレーム内のライン番号 (1 始まり) `n` が、映像ヘッドの記録できない区間か。垂直同期の頭から始まるとする
fn in_gap(s: &Standard, n: usize) -> bool {
    let len = (s.frame_total_lines as f32 * 0.5 * (1.0 - WRAP_DEG / 360.0)).round() as usize;
    s.vsync_line.iter().any(|v| {
        let first = v.ceil() as usize;
        (first..first + len).contains(&n)
    })
}

/// ドロップアウト補償で何ライン前を使うか。1 ラインの副搬送波が NTSC 227.5 周期、PAL 283.75 周期
/// (+ V 軸の反転) なので、位相が揃うのは 2 ライン前・4 ライン前
pub fn doc_lines(s: &Standard) -> usize {
    match (s.line_samples & 3, s.is_pal()) {
        (_, true) => 4,
        (0, false) => 1,
        _ => 2,
    }
}

/// 再生したラインの同期・バーストの位置が、記録したラインからどれだけずれて見えるか [サンプル]。測れなければ None
fn timing_error(s: &Standard, play: &[f32], rec: &[f32]) -> Option<f32> {
    let coarse = find_sync_edge(play, s)? - find_sync_edge(rec, s)?;
    if coarse.abs() > 6.0 {
        return None;
    }
    let ((ar, pr), (ap, pp)) = (burst(s, rec), burst(s, play));
    if ar < MIN_BURST || ap < 0.3 * ar {
        return Some(coarse);
    }
    // 遅れると位相は減る。1 サンプル = 90°。周期の取り違えは同期の位置で決める
    let fine = wrap(pr - pp) / FRAC_PI_2;
    Some(fine + ((coarse - fine) / 4.0).round() * 4.0)
}

/// カラーバーストの (振幅, 位相)
fn burst(s: &Standard, line: &[f32]) -> (f32, f32) {
    let start = s.burst_start + 4;
    let n = (s.burst_end - s.burst_start - 8) & !3;
    let (mut re, mut im) = (0f32, 0f32);
    for (i, v) in line[start..start + n].iter().enumerate() {
        match (start + i) & 3 {
            0 => re += v,
            1 => im -= v,
            2 => re -= v,
            _ => im += v,
        }
    }
    let k = 2.0 / n as f32;
    ((re * re + im * im).sqrt() * k, im.atan2(re))
}

fn wrap(x: f32) -> f32 {
    x - TAU * (x / TAU).round()
}

fn shift_kernel() -> Vec<[f32; 2 * SHIFT_HALF]> {
    (0..=SHIFT_PHASES)
        .map(|k| {
            let frac = k as f32 / SHIFT_PHASES as f32;
            let mut w: [f32; 2 * SHIFT_HALF] = std::array::from_fn(|i| {
                let x = i as f32 - (SHIFT_HALF as f32 - 1.0) - frac;
                let sinc = if x.abs() < 1e-6 { 1.0 } else { (PI * x).sin() / (PI * x) };
                sinc * (0.5 + 0.5 * (PI * x / (SHIFT_HALF as f32 + 0.5)).cos())
            });
            let sum: f32 = w.iter().sum();
            w.iter_mut().for_each(|v| *v /= sum);
            w
        })
        .collect()
}

/// `out[n] = src(n - (shift + slope·n))`。ラインの外は `fill`
fn shift_line(kernel: &[[f32; 2 * SHIFT_HALF]], src: &[f32], out: &mut [f32], shift: f32, slope: f32, fill: f32) {
    let len = src.len() as isize;
    for (n, o) in out.iter_mut().enumerate() {
        let d = shift + slope * n as f32;
        // 整数と小数に分けてから足す (f32 の桁落ちを避ける)
        let whole = d.ceil();
        let phase = ((whole - d) * SHIFT_PHASES as f32).round() as usize;
        let first = n as isize - whole as isize - (SHIFT_HALF as isize - 1);
        let w = &kernel[phase];
        *o = if first >= 0 && first + 2 * SHIFT_HALF as isize <= len {
            let x = &src[first as usize..first as usize + 2 * SHIFT_HALF];
            x.iter().zip(w).map(|(a, b)| a * b).sum()
        } else {
            let at = |i: isize| if (0..len).contains(&i) { src[i as usize] } else { fill };
            w.iter().enumerate().map(|(i, b)| at(first + i as isize) * b).sum()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_core::timing::{NTSC, PAL};

    /// 記録できない区間は 1 フィールドに約 10 ライン (PAL 12 ライン) で、VITC のラインと有効映像に掛からない
    #[test]
    fn gap_stays_in_the_vertical_interval() {
        for (s, len, vitc) in [(&NTSC, 10, [14, 277]), (&PAL, 12, [19, 332])] {
            let gap: Vec<usize> = (1..=s.frame_total_lines).filter(|&n| in_gap(s, n)).collect();
            assert_eq!(gap.len(), 2 * len, "{:?}", s.kind);
            for n in gap {
                assert!(!vitc.contains(&n), "{n}");
                assert!(raster::line_info(s, n as u64 - 1).image_row.is_none(), "{n}");
            }
        }
    }

    /// 測定: 副搬送波とバーストの付いたラインを動かした量が読める
    #[test]
    fn burst_measures_a_shift() {
        for s in [&NTSC, &PAL] {
            let ls = s.line_samples;
            let mut rec = vec![0f32; ls];
            rec[..s.sync_end].fill(s.ire.sync);
            for n in s.burst_start..s.burst_end {
                rec[n] = 20.0 * (FRAC_PI_2 * n as f32 + 0.7).cos();
            }
            for d in [0.0, 0.3, -1.4, 3.2, -2.6] {
                let mut play = vec![0f32; ls];
                shift_line(&shift_kernel(), &rec, &mut play, d, 0.0, 0.0);
                let e = timing_error(s, &play, &rec).unwrap();
                assert!((e - d).abs() < 0.03, "{:?} {d}: {e}", s.kind);
            }
        }
    }
}
