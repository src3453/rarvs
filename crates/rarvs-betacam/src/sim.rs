//! 1 フィールドの記録 → テープ → 再生。
//!
//! 1. 記録: R'G'B' → Y, R-Y, B-Y (BT.601 の係数)。帯域制限し、Y には同期を付け、色差は CTDM にする ([`crate::ctdm`])
//! 2. テープ: Y・C それぞれをエンファシス → FM 記録 → 再生 → ディエンファシス ([`rarvs_fm_core::envelope`])。
//!    2 本のトラックは別のヘッドで読むので、時間軸の揺れ・ドロップアウト・目詰まりは別々に起きる。
//!    しわとトラッキングずれは 2 本に共通
//! 3. 再生: トラックごとに水平同期の後縁を測って時間軸を直し (TBC)、ドロップアウトを 1H 前のラインで補い、
//!    CTDM を 2 倍に伸張して R'G'B' に戻す
//!
//! C トラックは圧縮のために Y より 1 ライン遅れて記録される (US4774594A)。同じラインの Y と色はテープ上で
//! 1 ラインずれた場所にあり、テープを横切る傷は輝度と色の別の行に出る。再生側は Y を 1 ライン遅らせて揃える。
//!
//! C トラックの時間軸が δ ずれると、伸張で 2δ になる。TBC を切ると色は輝度の 2 倍揺れる。

use crate::ctdm::{CtdmLayout, level};
use crate::params::BetacamParams;
use rarvs_core::filter::{Biquad, fractional_shift};
use rarvs_core::rng::Rng;
use rarvs_core::timing::{MAX_LINE_SAMPLES, Standard};
use rarvs_core::video::VideoFrame;
use rarvs_tape::defects::{DefectConfig, DefectTimeline};
use rarvs_tape::doc::{self, Doc, Fill};
use rarvs_fm_core::envelope::{Channel, LowpassCache, TrackFm, convolve, settled};
use rarvs_fm_core::{Dropout, spacing_loss};
use rayon::prelude::*;

const STREAM_Y: u64 = 0x4243_0001;
const STREAM_C: u64 = 0x4243_0002;
const STREAM_TIME: u64 = 0x4243_0003;
/// C トラックの欠陥の乱数を Y と分けるための値
const C_DEFECT_SEED: u64 = 0x4354_444d_0000_0001;

/// C トラックは Y トラックより狭い (73 µm / 86 µm)。再生 RF は幅に比例し、雑音は幅の平方根に比例する
const C_TRACK_NOISE: f32 = 1.085;
/// CTDM は Y より何ライン遅れて記録されるか
const C_DELAY_LINES: usize = 1;
/// 記録側の帯域制限の -3 dB 点を設定値よりどれだけ上に置くか。FM の側波帯の損失・復調後のローパス・CTDM の
/// 補間も高域を落とすので、記録から再生までの全体で設定値がほぼ -3 dB になるようにする
const RECORD_MARGIN: f32 = 1.15;
/// 復調後のローパスを、記録側の帯域制限よりどれだけ広く取るか
const POST_MARGIN: f32 = 1.15;
/// 帯域制限 FIR のタップ数
const FIR_TAPS: usize = 63;
/// 同期の後縁を探す範囲 (公称位置の前後) [サンプル]
const SYNC_SEARCH: usize = 14;

/// テープと走行系の設定 (呼び出し側の共通のテープ設定から作る)
#[derive(Clone)]
pub struct TapeConfig {
    /// Y の FM 搬送波 [Hz]: シンクチップ、白
    pub y_fm_hz: [f32; 2],
    /// Y の帯域 (記録から再生までの全体で約 -3 dB) [Hz]
    pub y_bw_hz: f32,
    /// 色差の帯域 (圧縮する前) [Hz]
    pub c_bw_hz: f32,
    /// 再生伝送路の帯域 [Hz]
    pub channel_bw_hz: f32,
    /// RF ノイズ (搬送波振幅 1 に対する、伝送路の帯域内の rms)
    pub noise: f32,
    pub emphasis_db: f32,
    pub emphasis_hz: f32,
    /// エンファシス後のクリップ [IRE]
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

/// 1 本のトラックの再生結果
struct Playback {
    /// TBC のラインメモリ (4fsc)
    lines: Vec<f32>,
    /// 同期の後縁の公称位置からのずれ [サンプル] (復調出力の上で。測れなければ None)
    edge: Vec<Option<f32>>,
}

impl Playback {
    fn new() -> Self {
        Self { lines: Vec::new(), edge: Vec::new() }
    }
}

/// 1 デッキぶんの状態
pub struct BetacamSim {
    std: &'static Standard,
    layout: CtdmLayout,
    y_defects: DefectTimeline,
    c_defects: DefectTimeline,
    jitter_state: f32,
    y_play: Playback,
    c_play: Playback,
    /// 記録する信号 (Y, CTDM)
    y_rec: Vec<f32>,
    c_rec: Vec<f32>,
    /// 前のフィールドで作ったフィルタの係数 (設定が同じ間は使い回す)
    y_fir: LowpassCache,
    c_fir: LowpassCache,
    y_fm: Option<Channel>,
    c_fm: Option<Channel>,
    out: VideoFrame,
}

impl BetacamSim {
    pub fn new(std: &'static Standard) -> Self {
        let (w, h) = std.image_size();
        Self {
            std,
            layout: CtdmLayout::new(std),
            y_defects: DefectTimeline::new(std.raster_lines),
            c_defects: DefectTimeline::new(std.raster_lines),
            jitter_state: 0.0,
            y_play: Playback::new(),
            c_play: Playback::new(),
            y_rec: Vec::new(),
            c_rec: Vec::new(),
            y_fir: LowpassCache::default(),
            c_fir: LowpassCache::default(),
            y_fm: None,
            c_fm: None,
            out: VideoFrame::new(w, h),
        }
    }

    pub fn layout(&self) -> CtdmLayout {
        self.layout
    }

    /// 特殊再生・トラッキングによるラスタのラインごとの RF レベル (空 = 通常再生)。次の [`Self::process`] で使う
    pub fn set_rf(&mut self, rf: &[f32]) {
        self.y_defects.scan_rf.clear();
        self.y_defects.scan_rf.extend_from_slice(rf);
    }

    /// 特殊再生で各ラインに読むトラックと、その何ライン目か (空 = 通常再生)。次の [`Self::process`] で使う
    pub fn set_tracks(&mut self, tracks: &[Option<(i64, usize)>]) {
        for d in [&mut self.y_defects, &mut self.c_defects] {
            d.scan_tracks.clear();
            d.scan_tracks.extend_from_slice(tracks);
        }
    }

    /// `input` のフィールド `index` の行 (偶奇 = `index & 1`) を記録・再生する。返す画像も同じ行だけが新しい。
    /// `extra_time` はラスタのラインごとの追加の時間軸のずれ [サンプル] (特殊再生のスキュー。空ならなし)
    pub fn process(&mut self, input: &VideoFrame, index: u64, c: &TapeConfig, p: &BetacamParams, extra_time: &[f32], seed: u64) -> &VideoFrame {
        let s = self.std;
        assert_eq!((input.width, input.height), s.image_size());
        let parity = (index & 1) as u8;

        // 欠陥: Y の側は音声と共有するタイムラインと同じ。C は別のヘッドなのでドロップアウトと目詰まりだけ別に引く
        self.y_defects.step(&c.defects, seed, index, parity);
        let c_center = 0.5e6 * (p.c_fm_low_mhz + p.c_fm_high_mhz);
        let c_cfg = DefectConfig { tracking_error: 0.0, crease_rate: 0.0, scratch_rate: 0.0, f_mid_hz: c_center, ..c.defects };
        self.c_defects.step(&c_cfg, seed ^ C_DEFECT_SEED, index, parity);
        // 縦傷は隣り合う Y と C のトラックを続けて横切る
        self.c_defects.add_scratches(&c.defects, seed, index);

        self.record(input, parity, c, p);
        let first = s.active_raster_index(parity);
        let common = self.time_base(first, index, c, extra_time, seed);
        self.play_y(first, index, c, seed);
        self.play_c(first, index, c, p, seed);
        self.correct(first, index, c, p, &common, seed);
        self.reconstruct(parity, p);
        &self.out
    }

    /// 映像 → Y (同期付き、IRE) と CTDM 信号
    fn record(&mut self, input: &VideoFrame, parity: u8, c: &TapeConfig, p: &BetacamParams) {
        let s = self.std;
        let (ls, fl, aw) = (s.line_samples, s.field_lines, s.active_width);
        let lv = s.ire;
        let y_fir = self.y_fir.get(FIR_TAPS, c.y_bw_hz * RECORD_MARGIN, s.fs);
        let c_fir = self.c_fir.get(FIR_TAPS, c.c_bw_hz * RECORD_MARGIN, s.fs);
        let layout = self.layout;
        let mismatch = 1.0 + p.gain_mismatch_pct / 100.0;
        self.y_rec.resize(ls * fl, 0.0);
        self.c_rec.resize(ls * fl, 0.0);
        self.y_rec.par_chunks_mut(ls).zip(self.c_rec.par_chunks_mut(ls)).enumerate().for_each(|(l, (y_out, c_out))| {
            let row = &input.data[(2 * l + parity as usize) * aw * 3..][..aw * 3];
            let mut y = [0f32; MAX_LINE_SAMPLES];
            y[..ls].fill(lv.blank);
            y[..s.sync_end].fill(lv.sync);
            let mut ry = vec![0f32; aw];
            let mut by = vec![0f32; aw];
            for (n, px) in row.chunks_exact(3).enumerate() {
                let yy = 0.299 * px[0] + 0.587 * px[1] + 0.114 * px[2];
                y[s.active_start + n] = lv.black + lv.span() * yy;
                ry[n] = (px[0] - yy) * (0.5 / 0.701);
                by[n] = (px[2] - yy) * (0.5 / 0.886);
            }
            convolve(y_fir, &y[..ls], y_out);
            let mut ry_f = vec![0f32; aw];
            let mut by_f = vec![0f32; aw];
            convolve(c_fir, &ry, &mut ry_f);
            convolve(c_fir, &by, &mut by_f);
            by_f.iter_mut().for_each(|v| *v *= mismatch);
            layout.multiplex(&ry_f, &by_f, c_out);
        });
    }

    /// 2 本のトラックに共通の時間軸のずれ [サンプル] (ラインごと。末尾に CTDM の遅れのぶんを足した長さ)
    fn time_base(&mut self, first: usize, index: u64, c: &TapeConfig, extra: &[f32], seed: u64) -> Vec<f32> {
        let s = self.std;
        let mut rng = Rng::derive(seed, index, 0, STREAM_TIME);
        let rho = c.jitter_correlation.clamp(0.0, 0.999);
        let innov = c.jitter.max(0.0) * (1.0 - rho * rho).sqrt();
        (0..s.field_lines + C_DELAY_LINES)
            .map(|l| {
                self.jitter_state = rho * self.jitter_state + innov * rng.normal();
                let r = first + l;
                let t = index as f32 / s.field_rate + r as f32 * s.line_time();
                self.jitter_state
                    + c.wow * (std::f32::consts::TAU * c.wow_hz * t).sin()
                    + c.skew * (-(r as f32) / 10.0).exp()
                    + extra.get(r).copied().unwrap_or(0.0)
            })
            .collect()
    }

    fn play_y(&mut self, first: usize, index: u64, c: &TapeConfig, seed: u64) {
        let s = self.std;
        let lv = s.ire;
        let d = &self.y_defects;
        let track = Track {
            fm: Channel::cached(&mut self.y_fm, track_fm(c, s, (c.y_fm_hz[0], c.y_fm_hz[1]), (lv.sync, lv.white), c.y_bw_hz * POST_MARGIN, c.noise)),
            clip: (lv.sync - 20.0, c.white_clip_ire.max(lv.white)),
            sync: (lv.sync, lv.blank),
            stream: STREAM_Y,
        };
        let state = |l: usize| (d.rf_track[first + l], d.line_spacing[first + l], d.drops[first + l].as_slice());
        track.play(s, c, &self.y_rec, state, index, seed, &mut self.y_play);
    }

    fn play_c(&mut self, first: usize, index: u64, c: &TapeConfig, p: &BetacamParams, seed: u64) {
        let s = self.std;
        let (low, high) = (p.c_fm_low_mhz.min(p.c_fm_high_mhz - 0.1), p.c_fm_high_mhz);
        let (y, d) = (&self.y_defects, &self.c_defects);
        let clip = (c.white_clip_ire - s.ire.white).max(0.0) + level::PEAK;
        let track = Track {
            // 圧縮したので帯域は 2 倍
            fm: Channel::cached(
                &mut self.c_fm,
                track_fm(c, s, (low * 1e6, high * 1e6), (-level::PEAK, level::PEAK), 2.0 * c.c_bw_hz * POST_MARGIN, c.noise * C_TRACK_NOISE),
            ),
            clip: (-clip, clip),
            sync: (level::SYNC, level::ZERO),
            stream: STREAM_C,
        };
        let r0 = first + C_DELAY_LINES;
        let state = |l: usize| {
            let r = r0 + l;
            (y.rf_track[r], y.crease_spacing[r] + d.line_spacing[r], d.drops[r].as_slice())
        };
        track.play(s, c, &self.c_rec, state, index, seed, &mut self.c_play);
    }

    /// TBC とドロップアウト補償。`lines` を時間軸を直したラインメモリの内容にする
    fn correct(&mut self, first: usize, index: u64, c: &TapeConfig, p: &BetacamParams, common: &[f32], seed: u64) {
        let s = self.std;
        let ns = s.fs * 1e-9;
        let range = p.tbc_range_us.max(0.0) * 1e-6 * s.fs;
        let c_center = 0.5e6 * (p.c_fm_low_mhz + p.c_fm_high_mhz);
        let y_center = 0.5 * (c.y_fm_hz[0] + c.y_fm_hz[1]);
        let tracks = [
            (&mut self.y_play, &self.y_defects, STREAM_Y, 0, 0.0, y_center, s.ire.black + c.gray_ire / 100.0 * s.ire.span()),
            (&mut self.c_play, &self.c_defects, STREAM_C, C_DELAY_LINES, p.track_skew_ns * ns, c_center, level::ZERO),
        ];
        let rf_track = &self.y_defects.rf_level;
        for (play, defects, stream, delay, skew, center, gray) in tracks {
            // ラインごとに残る時間軸のずれ (TBC の補正は前のラインの値を引き継ぐので逐次)
            let mut held = skew;
            let shifts: Vec<f32> = play
                .edge
                .iter()
                .enumerate()
                .map(|(l, edge)| {
                    let mut rng = Rng::derive(seed, index, l as u64, stream ^ STREAM_TIME);
                    let off = common[l + delay] + skew + p.head_jitter_ns.max(0.0) * ns * rng.normal();
                    if !p.tbc {
                        return off;
                    }
                    // 同期を見失ったラインは前のラインの補正量を保つ
                    if let Some(e) = edge {
                        held = off + e;
                    }
                    off - held.clamp(-range, range)
                })
                .collect();
            let ls = s.line_samples;
            play.lines.par_chunks_mut(ls).zip(&shifts).for_each(|(line, &shift)| {
                let mut tmp = [0f32; MAX_LINE_SAMPLES];
                tmp[..ls].copy_from_slice(line);
                fractional_shift(&tmp[..ls], line, shift, 0.0);
            });
            if !c.doc {
                continue;
            }
            // ドロップアウト補償: エンベロープの落ちた区間を、1H 前のラインメモリの内容で埋める
            let r0 = first + delay;
            let bars = c.noise_bars.map_or_else(Vec::new, |d| {
                let lost = doc::envelope_drops(rf_track, r0..r0 + s.field_lines, ls, c.doc_threshold_db, seed, index);
                d.plan(&doc::merge(lost), (r0 + s.field_lines) * ls, ls, r0 * ls..(r0 + 1) * ls, 0..ls)
            });
            let mut bars = bars.iter().peekable();
            for l in 0..s.field_lines {
                let r = r0 + l;
                // 最初のラインには、置き換える前のラインがない
                let drops = if l > 0 { defects.drops[r].as_slice() } else { &[] };
                for &(a, b, depth) in drops {
                    let rf = rf_track[r] * spacing_loss(center, c.writing_speed, depth);
                    if -20.0 * rf.max(1e-9).log10() < c.doc_threshold_db {
                        continue;
                    }
                    let at = |v: usize, pad: isize| (v as isize + shifts[l].round() as isize + pad).clamp(0, ls as isize) as usize;
                    // ディエンファシスの尾を引くので、後ろは少し長めに置き換える
                    let (a, b) = (at(a, -6), at(b, 16));
                    if a < b {
                        let (prev, cur) = play.lines.split_at_mut(l * ls);
                        cur[a..b].copy_from_slice(&prev[(l - 1) * ls + a..(l - 1) * ls + b]);
                    }
                }
                // ノイズバー: 前のラインは補償した後のものなので、同じ画が縦に続く
                while let Some(d) = bars.next_if(|d| d.line == r) {
                    let at = l * ls + d.start..l * ls + d.end;
                    match d.fill {
                        Fill::Previous if l > 0 => play.lines.copy_within(at.start - ls..at.end - ls, at.start),
                        Fill::Gray => play.lines[at].fill(gray),
                        _ => {}
                    }
                }
            }
        }
    }

    /// ラインメモリ → 映像
    fn reconstruct(&mut self, parity: u8, p: &BetacamParams) {
        let s = self.std;
        let (ls, aw) = (s.line_samples, s.active_width);
        let lv = s.ire;
        let layout = self.layout;
        let (y_lines, c_lines) = (&self.y_play.lines, &self.c_play.lines);
        self.out.data.par_chunks_mut(2 * aw * 3).enumerate().for_each(|(l, rows)| {
            let row = &mut rows[parity as usize * aw * 3..][..aw * 3];
            let ctdm = &c_lines[l * ls..(l + 1) * ls];
            if p.show_ctdm {
                // 1 ライン全体 (同期も含む) を画面の幅に収める
                for (n, px) in row.chunks_exact_mut(3).enumerate() {
                    px.fill(0.5 + ctdm[n * ls / aw] / (2.0 * level::PEAK));
                }
                return;
            }
            let y = &y_lines[l * ls + s.active_start..][..aw];
            let mut ry = [0f32; MAX_LINE_SAMPLES];
            let mut by = [0f32; MAX_LINE_SAMPLES];
            layout.expand(ctdm, layout.ry_start, &mut ry[..aw]);
            layout.expand(ctdm, layout.by_start, &mut by[..aw]);
            for (n, px) in row.chunks_exact_mut(3).enumerate() {
                let yy = (y[n] - lv.black) / lv.span();
                let r = yy + ry[n] * (0.701 / 0.5);
                let b = yy + by[n] * (0.886 / 0.5);
                px[0] = r;
                px[1] = (yy - 0.299 * r - 0.114 * b) / 0.587;
                px[2] = b;
            }
        });
    }
}

/// 1 本のトラックの FM 記録・再生
struct Track<'c> {
    fm: &'c Channel,
    /// エンファシス後のクリップ (下, 上)
    clip: (f32, f32),
    /// 同期の先端とブランキングのレベル
    sync: (f32, f32),
    stream: u64,
}

impl Track<'_> {
    /// `state(l)` は記録ライン `l` の (RF レベル, スペーシング [m], ドロップアウト)
    #[allow(clippy::too_many_arguments)]
    fn play<'a>(
        &self,
        s: &Standard,
        c: &TapeConfig,
        rec: &[f32],
        state: impl Fn(usize) -> (f32, f32, &'a [Dropout]) + Sync,
        index: u64,
        seed: u64,
        out: &mut Playback,
    ) {
        let ls = s.line_samples;
        let pre = settled(Biquad::high_shelf_at(c.emphasis_hz, c.emphasis_db, s.fs), self.sync.0);
        let de = settled(Biquad::high_shelf_at(c.emphasis_hz, -c.emphasis_db, s.fs), self.sync.0);
        out.lines.resize(rec.len(), 0.0);
        out.edge.resize(rec.len() / ls, None);
        out.lines.par_chunks_mut(ls).zip(out.edge.par_iter_mut()).zip(rec.par_chunks(ls)).enumerate().for_each(|(l, ((line, edge), src))| {
            let mut buf = [0f32; MAX_LINE_SAMPLES];
            let mut f = pre;
            for (o, v) in buf.iter_mut().zip(src) {
                *o = f.process(*v).clamp(self.clip.0, self.clip.1);
            }
            let (rf, spacing, drops) = state(l);
            let mut rng = Rng::derive(seed, index, l as u64, self.stream);
            self.fm.process(&buf[..ls], rf, spacing, drops, &mut rng, line);
            let mut f = de;
            line.iter_mut().for_each(|v| *v = f.process(*v));
            *edge = sync_edge(line, s.sync_end, self.sync);
        });
    }
}

fn track_fm(c: &TapeConfig, s: &Standard, fm_hz: (f32, f32), level: (f32, f32), post_bw_hz: f32, noise: f32) -> TrackFm {
    TrackFm {
        fs: s.fs,
        level,
        fm_hz,
        channel_bw_hz: c.channel_bw_hz,
        post_bw_hz,
        noise,
        rf_gain: c.rf_gain,
        writing_speed: c.writing_speed,
        extra_spacing: c.extra_spacing,
    }
}

/// 水平同期の後縁の、公称位置からのずれ [サンプル]。前後が同期の先端・ブランキングにはっきり分かれていなければ None
fn sync_edge(line: &[f32], sync_end: usize, (tip, blank): (f32, f32)) -> Option<f32> {
    let thr = 0.5 * (tip + blank);
    let mean = |r: std::ops::Range<usize>| r.clone().map(|i| line[i]).sum::<f32>() / r.len() as f32;
    let n = (sync_end - SYNC_SEARCH..sync_end + SYNC_SEARCH).find(|&n| line[n - 1] < thr && line[n] >= thr)?;
    let margin = 0.25 * (blank - tip);
    if mean(n - 14..n - 4) > thr - margin || mean(n + 4..n + 14) < thr + margin {
        return None;
    }
    let pos = n as f32 - 1.0 + (thr - line[n - 1]) / (line[n] - line[n - 1]);
    // 記録側の後縁は sync_end - 1 と sync_end の中間
    Some(pos - (sync_end as f32 - 0.5))
}
