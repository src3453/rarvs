//! 再生側: 復調した 2 トラックの TCI 信号 → 画像。
//!
//! 1. 水平ディエンファシス
//! 2. TBC: トラックごとに、ラインごとの水平同期の後縁の位置を測ってずれを戻す (論文 §3-3(2))
//! 3. CAL でトラックごとの利得・オフセットを合わせる (論文 §3-2(4))
//! 4. テンポラル・ディエンファシス (フレーム巡回型 NR)
//! 5. TCI 分離 (色差 256 / 輝度 768) と、2 トラックのラインをフィールドに組み直す。
//!    エンベロープ検出で RF が落ちた区間は補う (DOC): 輝度は上下の行 (相手のトラック)、色差は 2 行上 (同じトラック)。
//!    トラックがまるごと読めないときは、輝度を相手のトラックだけで作り (縦の解像度が半分)、そのトラックの色差は消える
//! 6. 線順次の色差を垂直補間 (欠けた行は上下の平均)
//! 7. 2 フィールドを織り合わせて 768 × 1032 の画像にする。色差は 256 → 768 に補間

use crate::format::*;
use crate::signal::*;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct DecoderConfig {
    pub temporal: TemporalEmphasis,
    /// CAL によるトラック間のレベル補正
    pub cal: bool,
    /// トラックごとの TBC
    pub tbc: bool,
    /// TBC の補正範囲 [サンプル] (ラインメモリの余裕)。超えたぶんは残る
    pub tbc_range: f32,
    /// ドロップアウト補償と、読めないトラックの補間
    pub doc: bool,
    /// 垂直ブランキングの DATA ラインを画像の上端に 1 行だけ出す
    pub show_blanking: bool,
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self {
            temporal: TemporalEmphasis::default(),
            cal: true,
            tbc: true,
            tbc_range: 24.0,
            doc: true,
            show_blanking: false,
        }
    }
}

/// このライン数の割合以上が全面ドロップアウトなら、トラックが読めないとみなす
const DEAD_TRACK_RATIO: f32 = 0.8;
/// ドロップアウト補償で区間の前後に広げる幅 [サンプル]
const DOC_MARGIN: usize = 4;

pub struct Decoder {
    cfg: DecoderConfig,
    /// フィールドの偶奇ごとに、テンポラル・ディエンファシスの出力 (1 フレーム前)
    history: [Option<[Vec<f32>; 2]>; 2],
    /// フレーム (1032 行) の Y, Pb, Pr。輝度は 768、色差は 256 画素
    y: Vec<f32>,
    pb: Vec<f32>,
    pr: Vec<f32>,
    /// 直近の CAL から求めた [Sub, Main] の (利得, オフセット)
    last_cal: [(f32, f32); 2],
    /// 直近のフィールドで TBC が補正した量の rms [サンプル]
    last_tbc: [f32; 2],
    /// 直近のフィールドで読めなかったトラック
    last_dead: [bool; 2],
    /// フィールドごとに使い回す作業領域: 2 トラックの信号と、フィールドの輝度・色差
    tracks: [Vec<f32>; 2],
    fy: Vec<f32>,
    fc: Vec<f32>,
    /// 帰線を見せるときの TCI ライン → 768 画素 (同期・ブランキングごと縮める)
    blanking: Resampler,
    /// 画面の上端に出す DATA ライン (768 画素、正規化した輝度)
    blanking_line: Vec<f32>,
}

impl Decoder {
    pub fn new(cfg: DecoderConfig) -> Self {
        let h = ACTIVE_LINES_PER_FRAME;
        Self {
            cfg,
            history: [None, None],
            y: vec![0.0; Y_SAMPLES * h],
            pb: vec![0.0; C_SAMPLES * h],
            pr: vec![0.0; C_SAMPLES * h],
            last_cal: [(1.0, 0.0); 2],
            last_tbc: [0.0; 2],
            last_dead: [false; 2],
            tracks: [Vec::new(), Vec::new()],
            fy: vec![0.0; ACTIVE_LINES_PER_FIELD * Y_SAMPLES],
            fc: vec![0.0; ACTIVE_LINES_PER_FIELD * C_SAMPLES],
            blanking: Resampler::new(TCI_LINE_SAMPLES, Y_SAMPLES),
            blanking_line: vec![0.0; Y_SAMPLES],
        }
    }

    /// 設定を変える。テンポラル・ディエンファシスの有無が変わったら前フレームを捨てる
    pub fn set_config(&mut self, cfg: DecoderConfig) {
        if cfg.temporal.enabled != self.cfg.temporal.enabled {
            self.history = [None, None];
        }
        self.cfg = cfg;
    }

    /// 直近のフィールドで CAL から求めた補正 [Sub, Main] の (利得, オフセット)
    pub fn cal(&self) -> [(f32, f32); 2] {
        self.last_cal
    }

    /// 直近のフィールドで TBC が補正した量の rms [サンプル] [Sub, Main]
    pub fn tbc_correction(&self) -> [f32; 2] {
        self.last_tbc
    }

    /// 直近のフィールドで読めなかった (全面ドロップアウトの) トラック [Sub, Main]
    pub fn dead_tracks(&self) -> [bool; 2] {
        self.last_dead
    }

    pub fn decode_frame(&mut self, fields: &[TciField; 2]) -> Picture {
        let mut out = Picture { width: 0, height: 0, data: Vec::new() };
        self.decode_frame_into(fields, &mut out);
        out
    }

    /// [`Self::decode_frame`] と同じ。`out` のバッファを使い回す
    pub fn decode_frame_into(&mut self, fields: &[TciField; 2], out: &mut Picture) {
        for f in fields {
            self.decode_field(f);
        }
        self.picture_into(out);
    }

    /// 1 フィールドを復号してフレームの該当行を書き換える
    pub fn decode_field(&mut self, field: &TciField) {
        let mut tracks = std::mem::take(&mut self.tracks);
        for (d, s) in tracks.iter_mut().zip(&field.tracks) {
            d.clone_from(s);
        }

        // 1. 水平ディエンファシス
        let de = FirstOrder::de_emphasis(TCI_CLOCK_HZ);
        for buf in tracks.iter_mut() {
            buf.par_chunks_mut(TCI_LINE_SAMPLES).for_each(|l| de.run(l));
        }

        // 2. TBC
        if self.cfg.tbc {
            let range = self.cfg.tbc_range.max(0.0);
            let [a, b] = &mut tracks;
            let (ta, tb) = rayon::join(|| tbc(a, range), || tbc(b, range));
            self.last_tbc = [ta, tb];
        }

        // 3. CAL
        for (t, buf) in tracks.iter_mut().enumerate() {
            let (gain, offset) = if self.cfg.cal { measure_cal(buf) } else { (1.0, 0.0) };
            self.last_cal[t] = (gain, offset);
            if gain != 1.0 || offset != 0.0 {
                buf.par_iter_mut().for_each(|v| *v = (*v - offset) * gain);
            }
        }

        // 4. テンポラル・ディエンファシス
        let te = self.cfg.temporal;
        if let (true, Some(prev)) = (te.enabled, &self.history[field.parity as usize]) {
            for (cur, prev) in tracks.iter_mut().zip(prev) {
                cur.par_chunks_mut(TCI_LINE_SAMPLES)
                    .zip(prev.par_chunks(TCI_LINE_SAMPLES))
                    .skip(VBLANK_LINES)
                    .for_each(|(c, p)| {
                        for r in active_ranges() {
                            for (e, yp) in c[r.clone()].iter_mut().zip(&p[r]) {
                                *e = te.de(*e, *yp);
                            }
                        }
                    });
            }
        }
        if te.enabled {
            match &mut self.history[field.parity as usize] {
                Some(h) => {
                    for (h, t) in h.iter_mut().zip(&tracks) {
                        h.clone_from(t);
                    }
                }
                h @ None => *h = Some(tracks.clone()),
            }
        }

        // 5. TCI 分離とライン組み直し、ドロップアウト補償。6. 線順次の色差の垂直補間
        let rows = ACTIVE_LINES_PER_FIELD;
        let doc = self.cfg.doc;
        let dead = [0, 1].map(|t| doc && track_dead(&field.dropouts[t]));
        self.last_dead = dead;
        // 帰線を見せるときは、DATA ライン (128 ビット NRZ) を 1 行ぶん取り出しておく
        if self.cfg.show_blanking {
            let l = &tracks[Track::Sub as usize]
                [DATA_LINE * TCI_LINE_SAMPLES..(DATA_LINE + 1) * TCI_LINE_SAMPLES];
            self.blanking.apply(l, 1, &mut self.blanking_line);
            for v in self.blanking_line.iter_mut() {
                *v = (*v - level::BLACK) / (level::WHITE - level::BLACK);
            }
        }
        let (fy, fc) = (&mut self.fy, &mut self.fc);
        fy.par_chunks_mut(Y_SAMPLES).zip(fc.par_chunks_mut(C_SAMPLES)).enumerate().for_each(|(r, (fy, fc))| {
            let track = Track::of_row(r);
            let line = VBLANK_LINES + r / 2;
            let l = &tracks[track as usize][line * TCI_LINE_SAMPLES..(line + 1) * TCI_LINE_SAMPLES];
            for (o, v) in fy.iter_mut().zip(&l[Y_START..Y_START + Y_SAMPLES]) {
                *o = (v - level::BLACK) / (level::WHITE - level::BLACK);
            }
            for (o, v) in fc.iter_mut().zip(&l[C_START..C_START + C_SAMPLES]) {
                *o = (v - level::C_ZERO) / level::C_GAIN;
            }
        });
        if doc {
            conceal(fy, fc, field, dead);
        }
        self.tracks = tracks;
        // フレームの該当行 (偶奇のどちらか) へ書く。フレームは 2 行ずつ組にして、このフィールドの行だけ書き換える
        let parity = field.parity as usize;
        let (fy, fc) = (&self.fy, &self.fc);
        self.y.par_chunks_mut(2 * Y_SAMPLES).zip(fy.par_chunks(Y_SAMPLES)).for_each(|(d, s)| {
            d[parity * Y_SAMPLES..(parity + 1) * Y_SAMPLES].copy_from_slice(s);
        });
        self.pb.par_chunks_mut(2 * C_SAMPLES).zip(self.pr.par_chunks_mut(2 * C_SAMPLES)).enumerate().for_each(
            |(r, (pb, pr))| {
                let own = &fc[r * C_SAMPLES..(r + 1) * C_SAMPLES];
                // もう一方の色差: 上下の行 (相手のトラック) の平均。端は片側だけ
                let mut other = [0f32; C_SAMPLES];
                let up = r.checked_sub(1);
                let dn = (r + 1 < rows).then_some(r + 1);
                for (x, o) in other.iter_mut().enumerate() {
                    *o = match (up, dn) {
                        (Some(u), Some(d)) => 0.5 * (fc[u * C_SAMPLES + x] + fc[d * C_SAMPLES + x]),
                        (Some(u), None) => fc[u * C_SAMPLES + x],
                        (None, Some(d)) => fc[d * C_SAMPLES + x],
                        (None, None) => 0.0,
                    };
                }
                let (b, r_) = if track_is_sub(r) { (own, &other[..]) } else { (&other[..], own) };
                let dst = parity * C_SAMPLES..(parity + 1) * C_SAMPLES;
                pb[dst.clone()].copy_from_slice(b);
                pr[dst].copy_from_slice(r_);
            },
        );
    }

    /// 現在のフレームを R'G'B' の画像 (768 × 1032) にする
    pub fn picture(&self) -> Picture {
        let mut out = Picture { width: 0, height: 0, data: Vec::new() };
        self.picture_into(&mut out);
        out
    }

    /// [`Self::picture`] と同じ。`out` のバッファを使い回す
    pub fn picture_into(&self, out: &mut Picture) {
        let h = ACTIVE_LINES_PER_FRAME;
        let rx = Resampler::new(C_SAMPLES, Y_SAMPLES);
        out.width = Y_SAMPLES;
        out.height = h;
        out.data.resize(Y_SAMPLES * h, [0.0; 3]);
        let show = self.cfg.show_blanking;
        out.data.par_chunks_mut(Y_SAMPLES).enumerate().for_each(|(r, row)| {
            // 上端の 1 行だけ DATA ライン (輝度のみ) にする
            if show && r == 0 {
                for (o, &y) in row.iter_mut().zip(&self.blanking_line) {
                    *o = [y.clamp(0.0, 1.0); 3];
                }
                return;
            }
            let (mut pb, mut pr) = ([0f32; Y_SAMPLES], [0f32; Y_SAMPLES]);
            rx.apply(&self.pb[r * C_SAMPLES..(r + 1) * C_SAMPLES], 1, &mut pb);
            rx.apply(&self.pr[r * C_SAMPLES..(r + 1) * C_SAMPLES], 1, &mut pr);
            for (x, o) in row.iter_mut().enumerate() {
                *o = ypbpr_to_rgb([self.y[r * Y_SAMPLES + x], pb[x], pr[x]]).map(|v| v.clamp(0.0, 1.0));
            }
        });
    }
}

/// 全面ドロップアウトのラインが多いトラックは読めない
fn track_dead(drops: &[Vec<(usize, usize)>]) -> bool {
    let active = &drops[VBLANK_LINES..];
    let full = active.iter().filter(|d| d.iter().any(|&(s, e)| e - s >= TCI_LINE_SAMPLES * 9 / 10)).count();
    full as f32 >= DEAD_TRACK_RATIO * active.len() as f32
}

/// ドロップアウト補償 (フィールドの行の上で)
fn conceal(fy: &mut [f32], fc: &mut [f32], field: &TciField, dead: [bool; 2]) {
    let rows = ACTIVE_LINES_PER_FIELD;
    // 読めないトラック: 輝度は相手のトラックの上下の行の平均、色差 (Pb / Pr) は 0
    for r in 0..rows {
        let t = Track::of_row(r) as usize;
        if !dead[t] {
            continue;
        }
        let (up, dn) = (r.checked_sub(1), (r + 1 < rows).then_some(r + 1));
        for x in 0..Y_SAMPLES {
            fy[r * Y_SAMPLES + x] = neighbour_avg(fy, Y_SAMPLES, up, dn, x);
        }
        fc[r * C_SAMPLES..(r + 1) * C_SAMPLES].fill(0.0);
    }
    // ドロップアウトの区間
    for r in 0..rows {
        let t = Track::of_row(r) as usize;
        if dead[t] {
            continue;
        }
        let line = VBLANK_LINES + r / 2;
        for &(s, e) in &field.dropouts[t][line] {
            let (s, e) = (s.saturating_sub(DOC_MARGIN), (e + DOC_MARGIN).min(TCI_LINE_SAMPLES));
            // 輝度: 上下の行 (相手のトラック)
            let (ys, ye) = (s.max(Y_START), e.min(Y_START + Y_SAMPLES));
            let (up, dn) = (r.checked_sub(1), (r + 1 < rows).then_some(r + 1));
            for i in ys..ye {
                let x = i - Y_START;
                fy[r * Y_SAMPLES + x] = neighbour_avg(fy, Y_SAMPLES, up, dn, x);
            }
            // 色差: 2 行上 (同じトラック、同じ色差)。なければ 0
            let (cs, ce) = (s.max(C_START), e.min(C_START + C_SAMPLES));
            for i in cs..ce {
                let x = i - C_START;
                fc[r * C_SAMPLES + x] = if r >= 2 { fc[(r - 2) * C_SAMPLES + x] } else { 0.0 };
            }
        }
    }
}

fn neighbour_avg(p: &[f32], w: usize, up: Option<usize>, dn: Option<usize>, x: usize) -> f32 {
    match (up, dn) {
        (Some(u), Some(d)) => 0.5 * (p[u * w + x] + p[d * w + x]),
        (Some(u), None) => p[u * w + x],
        (None, Some(d)) => p[d * w + x],
        (None, None) => 0.0,
    }
}

/// 水平同期の後縁 (シンクチップ → ブランキング) が中間レベルを横切る位置の基準
const SYNC_EDGE: f32 = SYNC.end as f32 - 0.5;

/// 1 トラックぶんの TBC。ラインごとに同期の後縁を測り、ずれを戻す。後縁が見つからないラインは前のラインの
/// 補正量を保つ。補正範囲を超えたずれは範囲の端までしか戻さない。返り値は補正量の rms
fn tbc(buf: &mut [f32], range: f32) -> f32 {
    let mid = 0.5 * (level::SYNC + level::BLANK);
    let lo = (SYNC_EDGE - range - 2.0).floor().max(1.0) as usize;
    let hi = ((SYNC_EDGE + range + 2.0).ceil() as usize).min(C_START + 8);
    let mut prev = 0f32;
    let mut sum = 0f32;
    let mut errs = [0f32; CHANNEL_LINES];
    // FM のクリック (瞬間的なひげ) で誤らないよう、前後 SUSTAIN サンプルの平均がシンクチップ側・ブランキング側に
    // はっきり分かれている交差だけを候補にし、前のラインの位置に一番近いものを採る
    const SUSTAIN: usize = 6;
    let margin = 0.25 * (level::BLANK - level::SYNC);
    let hi = hi.min(TCI_LINE_SAMPLES - SUSTAIN);
    let lo = lo.max(SUSTAIN + 1);
    for (l, e) in buf.chunks(TCI_LINE_SAMPLES).zip(errs.iter_mut()) {
        let mean = |r: std::ops::Range<usize>| r.clone().map(|i| l[i]).sum::<f32>() / r.len() as f32;
        let found = (lo..hi)
            .filter(|&i| l[i - 1] < mid && l[i] >= mid)
            .filter(|&i| mean(i - 1 - SUSTAIN..i - 1) < mid - margin && mean(i + 1..i + 1 + SUSTAIN) > mid + margin)
            .map(|i| (i - 1) as f32 + (mid - l[i - 1]) / (l[i] - l[i - 1]) - SYNC_EDGE)
            .min_by(|a, b| (a - prev).abs().total_cmp(&(b - prev).abs()));
        let err = found.unwrap_or(prev);
        let err = err.clamp(-range, range);
        prev = err;
        sum += err * err;
        *e = err;
    }
    buf.par_chunks_mut(TCI_LINE_SAMPLES).zip(errs.par_iter()).for_each(|(l, &err)| {
        let tmp: [f32; TCI_LINE_SAMPLES] = l.try_into().unwrap_or_else(|_| unreachable!());
        rarvs_core::filter::fractional_shift(&tmp, l, -err, level::BLANK);
    });
    (sum / CHANNEL_LINES as f32).sqrt()
}

fn track_is_sub(r: usize) -> bool {
    Track::of_row(r) == Track::Sub
}

/// CAL ラインの黒と白の平らな部分の平均から (利得, オフセット) を求める。CAL が読めなければ補正しない
fn measure_cal(buf: &[f32]) -> (f32, f32) {
    let l = &buf[CAL_LINE * TCI_LINE_SAMPLES..(CAL_LINE + 1) * TCI_LINE_SAMPLES];
    let half = Y_SAMPLES / 2;
    let mean = |r: std::ops::Range<usize>| r.clone().map(|i| l[i]).sum::<f32>() / r.len() as f32;
    // 端の過渡を避けて中央の部分だけ
    let black = mean(Y_START + 64..Y_START + half - 64);
    let white = mean(Y_START + half + 64..Y_START + Y_SAMPLES - 64);
    let span = white - black;
    let nominal = level::WHITE - level::BLACK;
    if !(0.5 * nominal..2.0 * nominal).contains(&span) {
        return (1.0, 0.0);
    }
    (nominal / span, black - level::BLACK * span / nominal)
}
