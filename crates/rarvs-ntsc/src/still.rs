//! デジタルスチル: 一時停止のとき、テープを読み続ける代わりにフィールドメモリの絵を出す。
//!
//! 再生中はデッキの再生出力 (TBC の後、OSD の前) をメモリに書き続け、一時停止で書き込みを止めて読み出しに切り替える。
//! 止まったテープのノイズバーやトラックのずれは出ず、書き込んだ瞬間のテープのノイズが動かずに残る。
//!
//! 書き込みは再生した水平同期に合わせたクロックで行い、色はバーストに同期して復調したベースバンドで持つ。
//! 読み出しでは同期とバーストを作り直し、そのフィールドの副搬送波に色を載せ直す。同じ絵を何度出しても色の位相は続く。
//! 帰線区間のデータ (字幕・文字放送・VITC) はメモリに入らない。

use crate::raster;
use crate::timing::*;
use rarvs_composite::component::ComponentOut;
use rarvs_composite::field::Field;
use rarvs_composite::pal::{self, PB_PER_U, PR_PER_V};
use crate::pipeline::ReadCode;
use rarvs_fx::params::TbcParams;
use rarvs_fx::tbc::Tbc;
use rarvs_tape::deck::DigitalStill;
use rayon::prelude::*;

/// 色差をメモリに入れる帯域 [MHz]
const CHROMA_BW_MHZ: f32 = 1.5;
/// 同じフレームの 2 フィールドが必ず揃う数
const SLOTS: usize = 3;

/// 書き込んだままの再生信号
struct Slot {
    field: Field,
    /// 再生信号から読んだ VITC と LaserDisc のコード
    code: ReadCode,
    /// 入力のフレーム番号
    number: Option<u64>,
}

/// 読み出し用に Y と色差に直したフィールド (有効映像だけ)
struct Picture {
    parity: u8,
    /// [Y, U, V] × 有効映像の幅 × 行数 [IRE]
    data: Vec<[f32; 3]>,
    /// バーストの振幅 (4 サンプルごと)。受像機の ACC の効きが再生中と変わらないように残す
    burst: Vec<f32>,
}

#[derive(Default)]
pub(crate) struct StillMemory {
    /// 新しいものほど後ろ
    slots: Vec<Slot>,
    pictures: Vec<Picture>,
    /// `pictures` を作ったときの条件 (方式、ビット数、最後のフィールド番号)
    key: Option<(DigitalStill, u32, u64)>,
}

impl StillMemory {
    pub fn clear(&mut self) {
        self.slots.clear();
        self.pictures.clear();
        self.key = None;
    }

    /// 再生信号を 1 フィールド書き込む
    pub fn write(&mut self, field: &Field, code: ReadCode, number: Option<u64>) {
        let mut slot = if self.slots.len() < SLOTS {
            Slot { field: Field::new(field.std), code: ReadCode::default(), number: None }
        } else {
            self.slots.remove(0)
        };
        let f = &mut slot.field;
        f.set_index(field.index);
        f.set_separate(field.separate);
        f.data.copy_from_slice(&field.data);
        if field.separate {
            f.chroma.copy_from_slice(&field.chroma);
        }
        f.chroma_skew.extend_from_slice(&field.chroma_skew);
        (slot.code, slot.number) = (code, number);
        self.slots.push(slot);
    }

    /// 読み出すフィールド。まだ溜まっていなければ空
    fn pick(&self, mode: DigitalStill) -> &[Slot] {
        let n = self.slots.len();
        match mode {
            DigitalStill::Off => &[],
            DigitalStill::Field => &self.slots[n.saturating_sub(1)..],
            // 同じフレームの第 1・第 2 フィールドの、いちばん新しい組
            DigitalStill::Frame => {
                let pair = |i: usize| {
                    let (a, b) = (&self.slots[i].field, &self.slots[i + 1].field);
                    a.parity == 0 && a.index + 1 == b.index
                };
                (0..n.saturating_sub(1)).rev().find(|&i| pair(i)).map_or(&[], |i| &self.slots[i..i + 2])
            }
        }
    }

    pub fn ready(&self, mode: DigitalStill) -> bool {
        !self.pick(mode).is_empty()
    }

    /// 止めている絵の入力のフレーム番号
    pub fn number(&self, mode: DigitalStill) -> Option<u64> {
        self.pick(mode).last()?.number
    }

    /// 止めている絵のフィールド。フィールドスチルでは同じフィールドを出し続け、フレームスチルでは `parity` のまま
    pub fn parity(&self, mode: DigitalStill, parity: u8) -> u8 {
        match self.pick(mode) {
            [one] => one.field.parity,
            _ => parity,
        }
    }

    /// `field` を止めている絵で置き換え (Y/C 分離)、その絵から読んだコードを返す。[`Self::ready`] のときだけ呼ぶ
    pub fn read(&mut self, field: &mut Field, mode: DigitalStill, bits: u32) -> ReadCode {
        let Some(last) = self.pick(mode).last() else { return ReadCode::default() };
        let (code, key) = (last.code, (mode, bits, last.field.index));
        if self.key != Some(key) {
            self.pictures = self.pick(mode).iter().map(|s| Picture::new(&s.field, bits)).collect();
            self.key = Some(key);
        }
        let parity = field.parity;
        let picture = self.pictures.iter().find(|p| p.parity == parity).unwrap_or(&self.pictures[0]);
        picture.render(field);
        code
    }
}

impl Picture {
    fn new(src: &Field, bits: u32) -> Self {
        let s = src.std;
        let (ls, w) = (s.line_samples, s.active_width);
        let mut f = src.clone();
        // 書き込みクロック: 再生した同期に合わせる (ジッタの残りを凍らせない)
        let clock = TbcParams {
            enabled: true,
            window_samples: 80.0,
            gate_samples: 12.0,
            loop_gain: 0.5,
            error_rate: 0.0,
            residual_samples: 0.0,
            bits: 0,
            ..Default::default()
        };
        Tbc::new(s).process(&mut f, &clock, 0);
        if !f.separate {
            split_yc(&mut f);
        }
        let first = s.active_raster_index(f.parity);
        let burst = burst_envelope(&f, first..first + s.field_lines);
        ComponentOut::default().process_wide(&mut f, CHROMA_BW_MHZ);

        let lv = s.ire;
        let y_range = (lv.blank - 10.0, lv.white + 20.0);
        let c_range = 0.7 * lv.span();
        let mut data = vec![[0f32; 3]; w * s.field_lines];
        data.par_chunks_mut(w).enumerate().for_each(|(a, row)| {
            let at = (first + a) * ls + s.active_start;
            for (n, o) in row.iter_mut().enumerate() {
                *o = [
                    quantize(f.data[at + n], y_range.0, y_range.1, bits),
                    quantize(f.chroma[at + n] / PB_PER_U, -c_range, c_range, bits),
                    quantize(f.chroma_r[at + n] / PR_PER_V, -c_range, c_range, bits),
                ];
            }
        });
        Self { parity: f.parity, data, burst }
    }

    fn render(&self, field: &mut Field) {
        let s = field.std;
        let (ls, w) = (s.line_samples, s.active_width);
        let (frame, parity) = (field.frame, field.parity);
        field.set_separate(true);
        field.chroma_skew.clear();
        field.data.par_chunks_mut(ls).zip(field.chroma.par_chunks_mut(ls)).enumerate().for_each(|(l, (y, c))| {
            let sl = s.stream_line(l, frame, parity);
            let info = raster::line_info(s, sl);
            let (base, sv) = (s.line_phase_base_at(sl), if s.is_pal() { pal::switch(sl) } else { 1.0 });
            raster::render_blanking(s, &info, y);
            c.fill(0.0);
            if info.burst {
                for (k, amp) in self.burst.iter().enumerate() {
                    for n in s.burst_start + 4 * k..s.burst_start + 4 * k + 4 {
                        c[n] = if s.is_pal() {
                            amp * std::f32::consts::FRAC_1_SQRT_2 * pal::burst_wave(sv, n + base)
                        } else {
                            -amp * SIN4[(n + base) & 3]
                        };
                    }
                }
            }
            let line = info.image_row.filter(|r| r % 2 == parity as usize).map(|r| r / 2);
            if let (Some(a), Some((from, to))) = (line, info.video_span(s)) {
                // 対のフィールドでも同じ行をそのまま出す (補間はしない)
                let row = &self.data[a * w..(a + 1) * w];
                for n in from..to.min(ls) {
                    let v = row[n - s.active_start];
                    y[n] = v[0];
                    c[n] = v[1] * SIN4[(n + base) & 3] + sv * v[2] * COS4[(n + base) & 3];
                }
            }
        });
    }
}

fn quantize(v: f32, lo: f32, hi: f32, bits: u32) -> f32 {
    if bits == 0 {
        return v;
    }
    let steps = ((1u32 << bits.min(16)) - 1) as f32;
    let k = steps / (hi - lo);
    ((v - lo) * k).round().clamp(0.0, steps) / k + lo
}

/// コンポジット信号を、副搬送波が反転するラインとのくし形フィルタで Y と C に分ける (NTSC 1H、PAL 2H)
fn split_yc(f: &mut Field) {
    let (ls, rl) = (f.std.line_samples, f.std.raster_lines);
    let lag = if f.std.is_pal() { pal::COMB_LAG_LINES as usize } else { 1 };
    f.set_separate(true);
    let src = &f.data;
    f.chroma.par_chunks_mut(ls).enumerate().for_each(|(l, c)| {
        let line = |l: usize| &src[l * ls..(l + 1) * ls];
        let cur = line(l);
        let (a, b) = (line(l.checked_sub(lag).unwrap_or(l + lag)), line(if l + lag < rl { l + lag } else { l - lag }));
        let comb = |n: usize| 0.5 * cur[n] - 0.25 * (a[n] + b[n]);
        c.fill(0.0);
        for n in 2..ls - 2 {
            c[n] = 0.5 * comb(n) - 0.25 * (comb(n - 2) + comb(n + 2));
        }
    });
    f.data.par_iter_mut().zip(&f.chroma).for_each(|(y, c)| *y -= c);
}

/// バーストの包絡線 (4 サンプルごと) の、`lines` の平均。色の消えたラインでは 0 に近づく
fn burst_envelope(f: &Field, lines: std::ops::Range<usize>) -> Vec<f32> {
    let (s, ls) = (f.std, f.std.line_samples);
    let cycles = (s.burst_end - s.burst_start) / 4;
    let count = lines.len() as f32;
    let mut out = vec![0f32; cycles];
    for l in lines {
        let c = &f.chroma[l * ls + s.burst_start..][..4 * cycles];
        let z: Vec<(f32, f32)> = c.chunks_exact(4).map(|q| (q[0] - q[2], q[1] - q[3])).collect();
        let (x, y) = z.iter().fold((0.0, 0.0), |t, z| (t.0 + z.0, t.1 + z.1));
        let norm = x.hypot(y).max(1e-6);
        for (o, z) in out.iter_mut().zip(&z) {
            *o += 0.5 * (z.0 * x + z.1 * y) / norm / count;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{Connection, LumaModel, TapeFormat, YcSeparation};
    use crate::{Params, Pipeline, RgbFrame, RgbaFrame};

    fn params(mode: DigitalStill) -> Params {
        let mut p = Params::default();
        p.tape.enabled = true;
        p.encoder.enabled = true;
        p.deck.digital_still = mode;
        p
    }

    /// 横に並んだ色の帯と、行ごとの明るさの傾き
    fn picture(p: &Params, shift: usize) -> RgbFrame {
        let (w, h) = p.tv().image_size();
        let mut f = RgbFrame::new(w, h);
        for (i, px) in f.data.chunks_exact_mut(3).enumerate() {
            let (x, y) = (i % w, i / w);
            let k = (100 + 80 * y / h) as u8;
            px.copy_from_slice(&[[k, 40, 40], [40, k, 40], [40, 40, k], [k, k, k]][(x * 4 / w + shift) % 4]);
        }
        f
    }

    /// 画面の中央部の、画素ごとの差の平均
    fn diff(a: &RgbaFrame, b: &RgbaFrame) -> f32 {
        let (w, h) = (a.width, a.height);
        let (mut sum, mut n) = (0.0, 0.0);
        for y in h / 8..h * 7 / 8 {
            for i in (y * w + w / 8) * 4..(y * w + w * 7 / 8) * 4 {
                sum += (a.data[i] as f32 - b.data[i] as f32).abs();
                n += 1.0;
            }
        }
        sum / n
    }

    /// 帯ごとの色の平均 (テープのノイズを均す)
    fn colors(o: &RgbaFrame) -> Vec<f32> {
        let (w, h) = (o.width, o.height);
        let mean = |b: usize, c: usize| {
            let at = |y: usize, x: usize| o.data[(y * w + b * w / 4 + w / 16 + x) * 4 + c] as f32;
            (h / 4..h / 2).flat_map(|y| (0..w / 8).map(move |x| (y, x))).map(|(y, x)| at(y, x)).sum::<f32>() / ((h / 4) * (w / 8)) as f32
        };
        (0..12).map(|i| mean(i / 3, i % 3)).collect()
    }

    fn color_diff(a: &RgbaFrame, b: &RgbaFrame) -> f32 {
        colors(a).iter().zip(colors(b)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    fn play(pipe: &mut Pipeline, img: &RgbFrame, fields: usize) -> RgbaFrame {
        for _ in 0..fields {
            pipe.process_field(img);
        }
        pipe.output().clone()
    }

    /// 止めた後の入力は出ず、絵は止まり、色は再生中と変わらない。放送方式・接続・デッキの種類によらない
    #[test]
    fn holds_the_picture() {
        type Edit = fn(&mut Params);
        let cases: [(&str, Edit); 6] = [
            ("vhs", |_| {}),
            ("s-video", |p| p.output.connection = Connection::SVideo),
            ("component", |p| p.output.connection = Connection::Component),
            ("pal", |p| p.standard = TvStandard::Pal),
            ("type c", |p| {
                let t = &mut p.tape;
                // `src/lib/params.ts` の formatSpecs と同じ
                (t.format, t.luma_model) = (TapeFormat::TypeC, LumaModel::Fm);
                (t.fm_sync_mhz, t.fm_white_mhz, t.writing_speed_mps) = (7.06, 10.0, 25.59);
                (t.luma_bw_mhz, t.fm_channel_mhz, t.fm_noise) = (5.5, 16.0, 0.007);
                (t.emphasis_db, t.emphasis_mhz, t.white_clip_ire) = (8.0, 0.42, 250.0);
            }),
            ("betacam", |p| p.tape.format = TapeFormat::Betacam),
        ];
        cases.par_iter().for_each(|(name, edit)| {
            for mode in [DigitalStill::Field, DigitalStill::Frame] {
                let mut p = params(mode);
                edit(&mut p);
                p.decoder.yc_separation = YcSeparation::Comb;
                // 受像機に出るドットは副搬送波の周期 (NTSC 4 フィールド、PAL 8 フィールド) で繰り返す
                let period = if p.standard == TvStandard::Pal { 8 } else { 4 };
                let mut pipe = Pipeline::new(p.clone());
                let playing = play(&mut pipe, &picture(&p, 0), 12);
                pipe.set_still_hold(true);
                let other = picture(&p, 1);
                let a = play(&mut pipe, &other, 8);
                let b = play(&mut pipe, &other, period);
                let (color, moved) = (color_diff(&playing, &a), diff(&a, &b));
                assert!(color < 4.0, "{name} {mode:?}: 再生中との色の差 {color}\n{:.0?}\n{:.0?}", colors(&playing), colors(&a));
                assert!(moved < 0.05, "{name} {mode:?}: 止めた絵の動き {moved}");
                pipe.set_still_hold(false);
                let resumed = play(&mut pipe, &other, 8);
                assert!(color_diff(&a, &resumed) > 50.0, "{name} {mode:?}: 再生に戻らない");
            }
        });
    }

    /// フィールドスチルは片方のフィールドだけ、フレームスチルは同じフレームの両方のフィールドを出す
    #[test]
    fn field_and_frame() {
        for (mode, pair) in [(DigitalStill::Field, false), (DigitalStill::Frame, true)] {
            let s = &NTSC;
            let mut m = StillMemory::default();
            // 最後に書くのが第 1 フィールドでも、組は 1 つ前のフレームで揃う
            for i in 0..5u64 {
                let mut f = Field::new(s);
                f.set_index(i);
                f.set_separate(true);
                for l in 0..s.raster_lines {
                    let info = raster::line_info(s, f.stream_line(l));
                    raster::render_blanking(s, &info, f.line_mut(l));
                    f.line_mut(l)[s.active_start..s.active_end()].fill(20.0 + 10.0 * i as f32);
                }
                m.write(&f, ReadCode::default(), Some(i / 2));
            }
            let level = |m: &mut StillMemory, index: u64| {
                let mut f = Field::new(s);
                f.set_index(index);
                m.read(&mut f, mode, 0);
                f.line(f.active_index(100))[s.active_start + 300]
            };
            let got = [level(&mut m, 10), level(&mut m, 11)];
            let want = if pair { [40.0, 50.0] } else { [60.0, 60.0] };
            assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.5), "{mode:?}: {got:?}");
            assert_eq!(m.number(mode), Some(if pair { 1 } else { 2 }));
            assert_eq!([m.parity(mode, 0), m.parity(mode, 1)], if pair { [0, 1] } else { [0, 0] });
        }
    }

    #[test]
    fn quantizer_steps() {
        assert_eq!(quantize(12.3, 0.0, 100.0, 0), 12.3);
        assert!((quantize(40.0, 0.0, 90.0, 2) - 30.0).abs() < 1e-3);
        assert!((quantize(200.0, 0.0, 90.0, 2) - 90.0).abs() < 1e-3);
    }
}
