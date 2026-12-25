//! タイムベースコレクタ (ライン TBC)。
//!
//! 実機と同じく、再生信号を A/D 変換してラインメモリに書き込み、ラインごとに水平同期の位置を検出して
//! 基準のクロックで読み出し直す (= 検出した同期の位置ずれだけ逆にずらす)。ジッタ・ワウフラッタ・
//! スキュー・ヘッド切替の曲がりは補正範囲内なら消える。
//!
//! TBC エラーとして次のものが出る。
//! - 補正範囲 (ラインメモリの余裕) を超えた時間軸誤差はそのまま残る
//! - 同期の検出はゲート (前のラインの同期位置の付近) の中だけで行う。ゲートの外に同期が飛んだ
//!   (ヘッド切替・ドロップアウト・ノイズバー) ラインは同期を見失い、前の補正量を保持する。
//!   [`TbcParams::reacquire_lines`] ライン見失い続けるとゲートを開いて再捕捉する
//! - ノイズによる同期の誤トリガ。誤った位置がゲートの基準にもなるので、何ラインか続けて横にずれる
//! - 補正後に残る書き込みクロックのジッタと、A/D の量子化
//!
//! ヘッド切替では再生信号の位相が飛び、書き込みクロックが引き込むまでのラインの映像が横にずれる
//! ([`HeadSwitch`])。切替の広帯域のノイズはほとんど出ず、短い白い筋だけがわずかに残る。
//!
//! 同期・ブランキングは作り直すので、TBC が誤ったずれは受像機の AFC ではもう直らない。

use crate::params::TbcParams;
use rarvs_composite::field::Field;
use rarvs_core::filter::fractional_shift;
use rarvs_core::raster;
use rarvs_core::rng::Rng;
use rarvs_core::sync::find_sync_edge;
use rarvs_core::timing::*;
use rayon::prelude::*;

const STREAM_TBC: u64 = 11;
const STREAM_TBC_SWITCH: u64 = 0x5442_4300;

/// このフィールドで起きたヘッド切替
#[derive(Clone, Copy, Debug)]
pub struct HeadSwitch {
    /// 切替の起きるライン (フィールドバッファの番号)
    pub line: usize,
    /// 走行系のヘッド切替ノイズの量
    pub noise: f32,
}

impl HeadSwitch {
    /// 引き込みの終わりが有効映像の最後のラインに来る位置。実機ではずれたラインは画面の下端に固定されて動かない
    pub fn at_bottom(field: &Field, p: &TbcParams, noise: f32) -> Self {
        let s = field.std;
        let last = s.active_raster_index(field.parity) + s.field_lines - 1;
        Self { line: last.saturating_sub(p.switch_lines as usize), noise }
    }
}

pub struct Tbc {
    /// ゲートの基準となる同期の位置 (フィールドをまたいで保持)
    sync_pos: f32,
    /// 同期を見失っているライン数
    lost: u32,
    /// 直前に検出した (または保持している) 補正量
    held: f32,
    corrections: Vec<f32>,
    tmp: Vec<f32>,
}

impl Default for Tbc {
    fn default() -> Self {
        Self::new(&NTSC)
    }
}

impl Tbc {
    pub fn new(s: &Standard) -> Self {
        Self {
            sync_pos: s.sync_end as f32,
            lost: 0,
            held: 0.0,
            corrections: vec![0.0; s.raster_lines],
            tmp: vec![0.0; s.raster_lines * s.line_samples],
        }
    }

    /// 直前のフィールドでラインごとに掛けた補正量 [サンプル] (デバッグ用)
    pub fn corrections(&self) -> &[f32] {
        &self.corrections
    }

    /// `switch` はヘッド切替の位置 (LD のようにヘッド切替のない再生機では None)
    pub fn process(&mut self, field: &mut Field, p: &TbcParams, switch: Option<HeadSwitch>, seed: u64) {
        let s = field.std;
        let (fl, ls) = (s.raster_lines, s.line_samples);
        if self.tmp.len() != fl * ls {
            *self = Self::new(s);
        }
        let nominal = s.sync_end as f32;
        let window = p.window_samples.max(0.0);
        let gate = p.gate_samples.max(0.5);

        // --- 同期の検出と補正量 (逐次: ゲートは前のラインの結果に依存する) ---
        for l in 0..fl {
            let mut rng = Rng::derive(seed, field.index, l as u64, STREAM_TBC);
            let wide_open = self.lost >= p.reacquire_lines;
            let found = find_sync_edge(field.line(l), s)
                .filter(|&pos| wide_open || (pos - self.sync_pos).abs() <= gate);
            let mut pos = match found {
                Some(pos) => {
                    self.lost = 0;
                    Some(pos)
                }
                None => {
                    self.lost += 1;
                    None
                }
            };
            if rng.uniform() < p.error_rate {
                // 誤トリガ: ゲート内のどこかを同期と取り違える (ゲートを開いているときは補正範囲全体)
                let span = if wide_open { window.max(gate) } else { gate };
                pos = Some(self.sync_pos + (rng.uniform() * 2.0 - 1.0) * span);
                self.lost = 0;
            }
            if let Some(pos) = pos {
                self.sync_pos = pos;
                self.held = pos - nominal;
            }
            // 補正範囲を超えた分は直せない
            self.corrections[l] =
                self.held.clamp(-window, window) + rng.normal() * p.residual_samples;
        }

        // --- ラインメモリから読み出し直す ---
        let lv = s.ire;
        let corr = &self.corrections;
        let quant = (p.bits > 0 && p.bits < 24).then(|| {
            // A/D のレンジ: シンクチップの少し下〜ホワイトピークの少し上
            let (lo, hi) = (lv.sync - 10.0, lv.white + 40.0);
            let steps = (1u32 << p.bits.min(16)) as f32 - 1.0;
            (lo, hi, steps)
        });
        let regen = p.regenerate_sync;
        let separate = field.separate;
        // 同期を作り直すのは水平同期で始まるライン (垂直同期の区間の等化・幅広パルスと VBI のデータはそのまま通す)
        let (frame, parity) = (field.frame, field.parity);
        let hline: Vec<bool> = (0..fl)
            .map(|l| raster::line_info(s, s.stream_line(l, frame, parity)).has_hsync())
            .collect();
        let hline = &hline;
        self.tmp.copy_from_slice(&field.data);
        let src = &self.tmp;
        field
            .data
            .par_chunks_mut(ls)
            .enumerate()
            .for_each(|(l, out)| {
                let line = &src[l * ls..(l + 1) * ls];
                fractional_shift(line, out, -corr[l], lv.blank);
                if let Some((lo, hi, steps)) = quant {
                    let k = steps / (hi - lo);
                    for v in out.iter_mut() {
                        *v = ((*v - lo) * k).round().clamp(0.0, steps) / k + lo;
                    }
                }
                if regen && hline[l] {
                    out[..s.sync_end].fill(lv.sync);
                    out[s.sync_end..s.burst_start].fill(lv.blank);
                    out[s.burst_end..s.active_start].fill(lv.blank);
                    out[s.active_end().min(ls)..].fill(lv.blank);
                }
            });
        if separate {
            self.tmp.copy_from_slice(&field.chroma);
            let src = &self.tmp;
            field
                .chroma
                .par_chunks_mut(ls)
                .enumerate()
                .for_each(|(l, out)| {
                    fractional_shift(&src[l * ls..(l + 1) * ls], out, -corr[l], 0.0);
                    if regen && hline[l] {
                        out[..s.burst_start].fill(0.0);
                        out[s.burst_end..s.active_start].fill(0.0);
                        out[s.active_end().min(ls)..].fill(0.0);
                    }
                });
        }
        if let Some(sw) = switch {
            head_switch(field, p, sw, seed);
        }
    }
}

/// ヘッド切替の跡: 切替の瞬間 (ライン途中) から引き込みが終わるまで映像が横にずれ、短い白い筋が少し残る。
/// 同期とバーストは作り直した位置のままなので、色相が変わらないように副搬送波の周期単位でずらす
fn head_switch(field: &mut Field, p: &TbcParams, sw: HeadSwitch, seed: u64) {
    let s = field.std;
    let ls = s.line_samples;
    let (a0, a1) = (s.active_start, s.active_end().min(ls));
    let shift = (p.switch_shift_samples / 4.0).round() as isize * 4;
    let mut rng = Rng::derive(seed, field.index, sw.line as u64, STREAM_TBC_SWITCH);
    // 切替の瞬間はドラムの回転で決まるので、ライン内の位置も動かない
    let from = a0 + (a1 - a0) / 2;
    let end = (sw.line + 1).saturating_add(p.switch_lines as usize).min(s.raster_lines);
    for l in sw.line..end {
        let start = if l == sw.line { from } else { a0 };
        if p.switch_lines > 0 && shift != 0 {
            let shift_line = |line: &mut [f32], blank: f32| {
                let src = line[a0..a1].to_vec();
                for n in start..a1 {
                    let i = n as isize - a0 as isize - shift;
                    line[n] = if i >= 0 { src.get(i as usize).copied().unwrap_or(blank) } else { blank };
                }
            };
            shift_line(field.line_mut(l), s.ire.blank);
            if field.separate {
                shift_line(&mut field.chroma[l * ls..(l + 1) * ls], 0.0);
            }
        }
        // ずれて黒くなった右端には筋も出ない
        let (s0, s1) = if p.switch_lines > 0 {
            (start.max(a0.saturating_add_signed(shift.max(0))), a1.saturating_add_signed(shift.min(0)))
        } else {
            (start, a1)
        };
        if s0 >= s1 {
            continue;
        }
        // 平均で 1 ラインに 0.6 本
        let amount = 0.6 * (p.switch_streaks * sw.noise).max(0.0);
        let count = amount as usize + usize::from(rng.uniform() < amount.fract());
        for _ in 0..count {
            let at = s0 + (rng.uniform() * (s1 - s0) as f32) as usize;
            let len = 5.0 + 25.0 * rng.uniform();
            let level = 70.0 + 30.0 * rng.uniform();
            // 立ち上がりは急で、尾を引いて消える
            for (n, v) in field.line_mut(l)[at..s1].iter_mut().enumerate().take(len as usize) {
                let w = ((n as f32 + 1.0) / 3.0).min(1.0) * (1.0 - n as f32 / len);
                *v += (level - *v).max(0.0) * w;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_field(offsets: &[f32]) -> Field {
        let s = &NTSC;
        let mut f = Field::new(s);
        let ls = s.line_samples;
        let mut clean = vec![0f32; ls];
        for (n, v) in clean.iter_mut().enumerate() {
            *v = if n < s.sync_end {
                s.ire.sync
            } else if n >= 400 {
                s.ire.white
            } else {
                s.ire.black
            };
        }
        for l in 0..s.raster_lines {
            let off = offsets[l % offsets.len()];
            fractional_shift(&clean, &mut f.data[l * ls..(l + 1) * ls], off, s.ire.blank);
        }
        f
    }

    /// 白の立ち上がりの位置 (50 IRE を横切る位置)
    fn edge(line: &[f32]) -> f32 {
        for n in 200..line.len() {
            if line[n - 1] < 50.0 && line[n] >= 50.0 {
                return n as f32 - 1.0 + (50.0 - line[n - 1]) / (line[n] - line[n - 1]);
            }
        }
        f32::NAN
    }

    #[test]
    fn removes_jitter_within_window() {
        let offsets = [0.0, 3.5, -2.25, 5.0, 1.0, -4.0];
        let mut f = test_field(&offsets);
        let mut tbc = Tbc::default();
        let p = TbcParams {
            enabled: true,
            residual_samples: 0.0,
            bits: 0,
            gate_samples: 20.0,
            ..Default::default()
        };
        tbc.process(&mut f, &p, None, 1);
        let ls = NTSC.line_samples;
        // 同期のスライスの偏り (全ラインで同じ) を差し引くため、ずれのない 0 ライン目と比べる
        let e0 = edge(&f.data[..ls]);
        assert!((e0 - 400.0).abs() < 1.0, "line 0: edge {e0}");
        for l in 1..NTSC.raster_lines {
            let e = edge(&f.data[l * ls..(l + 1) * ls]);
            assert!((e - e0).abs() < 0.2, "line {l}: edge {e} (line 0: {e0})");
        }
    }

    #[test]
    fn residual_beyond_window() {
        let p = TbcParams {
            enabled: true,
            window_samples: 5.0,
            residual_samples: 0.0,
            bits: 0,
            reacquire_lines: 0,
            ..Default::default()
        };
        let ls = NTSC.line_samples;
        // 補正範囲で頭打ちになるラインは同期のスライスの偏りも直さないので、処理前の信号と比べる
        let e0 = edge(&test_field(&[0.0]).data[10 * ls..11 * ls]);
        let mut f = test_field(&[20.0]);
        Tbc::default().process(&mut f, &p, None, 1);
        let e = edge(&f.data[10 * ls..11 * ls]);
        // 20 サンプルのずれのうち 5 サンプルだけ直る
        assert!((e - e0 - 15.0).abs() < 0.2, "edge {e} (reference {e0})");
    }

    /// ヘッド切替の後の 1 ラインだけ映像が左へずれ、前後のラインと同期・バーストの区間は変わらない
    #[test]
    fn head_switch_displaces_one_line() {
        let p = TbcParams { enabled: true, residual_samples: 0.0, switch_streaks: 0.0, ..Default::default() };
        let run = |switch| {
            let mut f = test_field(&[0.0]);
            Tbc::default().process(&mut f, &p, switch, 1);
            f
        };
        let line = 200;
        let (a, b) = (run(None), run(Some(HeadSwitch { line, noise: 1.0 })));
        for l in (0..NTSC.raster_lines).filter(|l| !(line..=line + 1).contains(l)) {
            assert_eq!(a.line(l), b.line(l), "line {l}");
        }
        let moved = edge(b.line(line + 1)) - edge(a.line(line + 1));
        assert!((moved + 36.0).abs() < 0.01, "moved {moved}");
        let s = &NTSC;
        assert_eq!(a.line(line + 1)[..s.active_start], b.line(line + 1)[..s.active_start]);
        // 右端はずれたぶん黒くなる
        assert!(b.line(line + 1)[s.active_end() - 30] < 10.0);
        // 端のラインで切り替わってもはみ出さない
        run(Some(HeadSwitch { line: s.raster_lines - 1, noise: 1.0 }));
        run(Some(HeadSwitch { line: s.raster_lines, noise: 1.0 }));
    }
}
