//! CED の 1 フィールドずつのシミュレーション。

use crate::daxi::Daxi;
use crate::format::*;
use crate::groove::Disc;
use crate::mastering::{MARGIN_LINES, Master, Mastering};
use crate::params::CedParams;
use crate::pickup::{Demodulated, Pickup, Playback};
use crate::player::Player;
use crate::stylus::{Motion, Pass, Stylus};
use crate::timebase::{Span, TimeBase, Wobble};
use rarvs_composite::decoder::{Decoder, ReceiverSignals};
use rarvs_composite::encoder::encode_field_full;
use rarvs_composite::field::Field;
use rarvs_composite::params::{CableParams, DecoderParams, EncoderParams, SignalParams, VbiParams};
use rarvs_core::video::{RgbaFrame, VideoFrame};

/// 溝が戻ったときに見せる過去の長さ [回転]。
const HISTORY_REVS: u64 = 4;
/// DAXI で戻りを見つけたときに針を進める溝の数。
const KICK_GROOVES: u64 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CedStats {
    /// 番組の先頭からの時間 (プレイヤーの表示は分だけ)
    pub seconds: f32,
    /// 読めた DAXI のフィールド番号 (読めなければ直前の値)
    pub daxi_field: u32,
    pub daxi_ok: bool,
    pub radius_mm: f32,
    /// 平均の搬送波の振幅 [dB]
    pub carrier_db: f32,
    /// このフィールドで針が踏んだゴミ・傷の数
    pub hits: u32,
    /// 1 ライン前の信号に置き換えた割合 [%]
    pub substituted_percent: f32,
    /// 針の浮きの最大 [µm]
    pub lift_um: f32,
    /// 時間軸誤差の最大: 溝そのもの / アームストレッチャーの後 [µs]
    pub tbe_raw_us: f32,
    pub tbe_left_us: f32,
    /// 今、何回転ぶん過去の溝にいるか
    pub behind: u32,
    /// 再生を始めてからの溝飛びと、DAXI による補正の回数
    pub skips: u32,
    pub kicks: u32,
}

pub struct CedSim {
    format: CedFormat,
    field: Field,
    mastering: Mastering,
    /// 直近のフィールドの記録信号。添え字はフィールド番号 % 長さ
    masters: Vec<Master>,
    disc: Option<(CedParams, u64, Disc)>,
    stylus: Stylus,
    motion: Motion,
    timebase: TimeBase,
    wobble: Option<(Wobble, bool)>,
    raw: Vec<f64>,
    left: Vec<f64>,
    pickup: Pickup,
    demod: Demodulated,
    player: Player,
    decoder: Decoder,
    receiver: DecoderParams,
    cable: CableParams,
    rgba: RgbaFrame,
    out: VideoFrame,
    last: Option<(u64, u64)>,
    behind: u64,
    expected: u32,
    stats: CedStats,
}

impl CedSim {
    pub fn new(format: CedFormat) -> Self {
        let s = format.std();
        let (w, h) = format.image_size();
        Self {
            format,
            field: Field::new(s),
            mastering: Mastering::new(s),
            masters: vec![Master { index: u64::MAX, data: Vec::new() }; (HISTORY_REVS * FIELDS_PER_REV) as usize + 1],
            disc: None,
            stylus: Stylus::new(),
            motion: Motion::default(),
            timebase: TimeBase::default(),
            wobble: None,
            raw: Vec::new(),
            left: Vec::new(),
            pickup: Pickup::new(s),
            demod: Demodulated::default(),
            player: Player::new(s),
            decoder: Decoder::new(s),
            receiver: DecoderParams::default(),
            cable: CableParams::default(),
            rgba: RgbaFrame::new(w, h),
            out: VideoFrame::new(w, h),
            last: None,
            behind: 0,
            expected: 0,
            stats: CedStats::default(),
        }
    }

    pub fn set_decoder_params(&mut self, dec: &DecoderParams) {
        self.receiver = dec.clone();
    }

    /// 受像機までの AV ケーブルのノイズを反映する
    pub fn set_cable_params(&mut self, cable: &CableParams) {
        self.cable = *cable;
    }

    /// 1 フィールドぶん再生する。返す画像はフレーム全体。
    pub fn process(&mut self, input: &VideoFrame, parity: u8, frame: u64, p: &CedParams, seed: u64) -> &VideoFrame {
        let s = self.format.std();
        assert_eq!((input.width, input.height), self.format.image_size());
        let index = 2 * frame + (parity as u64 & 1);
        let base = field_at_minutes(s, p.disc.start_minutes);
        if self.last.is_none_or(|(i, b)| i + 1 != index || b != base) {
            self.restart();
        }
        self.last = Some((index, base));
        if self.disc.as_ref().is_none_or(|(q, sd, _)| q.defects != p.defects || *sd != seed) {
            self.disc = Some((p.clone(), seed, Disc::new(s, p, seed)));
        }
        let disc = &self.disc.as_ref().unwrap().2;

        // カッティング
        self.field.set_index(index);
        self.field.set_separate(true);
        let no_vbi = VbiParams { enabled: false, ..Default::default() };
        encode_field_full(input, &mut self.field, &EncoderParams::default(), &SignalParams::default(), &no_vbi, seed);
        let disc_field = base + index;
        let slots = self.masters.len() as u64;
        self.mastering.run(&self.field, Daxi { field: disc_field as u32, band: 1 }, &mut self.masters[(index % slots) as usize]);

        // 針の位置
        let revs = lines_per_rev(s);
        let disc_line = (base / 2 * s.frame_total_lines as u64 + self.field.stream_line(0)) as i64 - MARGIN_LINES as i64;
        let live_rev = disc_line as f64 / revs;
        let end_rev = (START_RADIUS_M - END_RADIUS_M) / GROOVE_PITCH_M;
        let rev = (live_rev - self.behind as f64).max(0.0);
        // 内周の終わりから先は、最後の溝を回り続ける
        let rev = if rev > end_rev { end_rev.floor() + rev.fract() } else { rev };
        let radius = radius_at(rev);
        let velocity = groove_velocity(s, radius);
        let lines = s.raster_lines + 2 * MARGIN_LINES;
        let handover = s.stream_lines(parity);
        let pass = Pass {
            rev,
            rev_per_line: 1.0 / revs,
            velocity,
            handover,
            lines,
            waviness_m: p.disc.waviness_um.max(0.0) as f64 * 1e-6,
            visit: index,
        };
        self.stylus.run(s, disc, &p.stylus, &pass, seed, &mut self.motion);

        // 時間軸
        let wobble = Wobble {
            eccentric_m: p.disc.eccentricity_um.max(0.0) as f64 * 1e-6,
            warp_m: 0.5e-3 * p.disc.warp_mm.max(0.0) as f64,
            eccentric_phase: disc.eccentric_phase,
            warp_phase: disc.warp_phase,
        };
        if self.wobble != Some((wobble, p.player.arm_stretcher)) {
            self.wobble = Some((wobble, p.player.arm_stretcher));
            self.timebase.reset();
        }
        let span = Span { rev, rev_per_line: 1.0 / revs, velocity, lines: lines + 1, handover };
        self.timebase.run(s, &wobble, p.player.arm_stretcher, &span, &mut self.raw, &mut self.left);
        // 余白より大きなずれは表せない
        let limit = (MARGIN_LINES as f64 - 0.2) * line_time(s);
        self.left.iter_mut().for_each(|e| *e = e.clamp(-limit, limit));

        // どの溝の信号を読むか。溝飛びの後は別の回転の同じところになる
        let after = self.motion.skip.map(|k| (k.line, self.land(index, k.grooves)));
        let source = |behind: u64| &self.masters[((index - behind * FIELDS_PER_REV) % slots) as usize].data[..];
        let ls = s.line_samples;
        let play = Playback {
            lines: (0..lines)
                .map(|l| {
                    let behind = match after {
                        Some((at, b)) if l > at => b,
                        _ => self.behind,
                    };
                    &source(behind)[l * ls..(l + 1) * ls]
                })
                .collect(),
            first_line: disc_line,
            velocity,
            motion: &self.motion,
            delay: &self.left,
            field_index: index,
            seed,
        };
        self.pickup.run(p, &play, &mut self.demod);

        // プレイヤー
        let played = self.player.run(&p.player, &mut self.demod, &self.left[MARGIN_LINES..], &mut self.field);
        rarvs_composite::cable::process(&mut self.field, &self.cable, seed);
        self.decoder.decode_field(&self.field, &self.receiver, false, &mut self.rgba);
        rgba_to_video(&self.rgba, &mut self.out);

        let peak = |v: &[f64]| v.iter().fold(0f64, |m, x| m.max(x.abs())) as f32 * 1e6;
        self.stats = CedStats {
            seconds: disc_field as f32 / s.field_rate,
            daxi_field: played.daxi.map_or(self.stats.daxi_field, |d| d.field),
            daxi_ok: played.daxi.is_some(),
            radius_mm: radius as f32 * 1e3,
            carrier_db: self.demod.carrier_db,
            hits: self.motion.covers.len() as u32,
            substituted_percent: 100.0 * played.substituted,
            lift_um: self.motion.peak_lift() * 1e6,
            tbe_raw_us: peak(&self.raw),
            tbe_left_us: peak(&self.left),
            behind: self.behind as u32,
            ..self.stats
        };
        if let Some((_, behind)) = after {
            self.behind = behind;
            self.stats.skips += 1;
        }
        // 読めたフィールド番号が予定より小さければ、溝が戻っている
        self.expected = self.expected.max(played.daxi.map_or(0, |d| d.field));
        if p.player.groove_correction && self.behind > 0 && played.daxi.is_some_and(|d| d.field < self.expected) {
            self.behind = self.behind.saturating_sub(KICK_GROOVES);
            self.stats.kicks += 1;
        }
        self.expected += 1;
        // 次のフィールドの分の過去がもう残っていなければ、今の位置へ戻す
        if !self.available(index + 1, self.behind) {
            self.behind = 0;
        }
        &self.out
    }

    /// 針が `grooves` だけ飛んだ後の遅れ [回転]。先の溝の映像はまだないので、進む向きは今の位置までとする。
    fn land(&self, index: u64, grooves: i32) -> u64 {
        let behind = (self.behind as i64 - grooves as i64).max(0) as u64;
        if self.available(index, behind) { behind } else { self.behind }
    }

    fn available(&self, index: u64, behind: u64) -> bool {
        let back = behind * FIELDS_PER_REV;
        back == 0
            || index.checked_sub(back).is_some_and(|i| self.masters[(i % self.masters.len() as u64) as usize].index == i)
    }

    fn restart(&mut self) {
        self.stylus.reset();
        self.timebase.reset();
        self.player.reset();
        self.masters.iter_mut().for_each(|m| m.index = u64::MAX);
        self.behind = 0;
        self.expected = 0;
        self.stats = CedStats::default();
    }

    /// スコープ表示用のコンポジット信号。
    pub fn composite(&self) -> &Field {
        &self.field
    }

    /// 受像機の中の Y・C・Pb・Pr (波形表示用)
    pub fn receiver_signals(&self) -> Option<ReceiverSignals> {
        self.decoder.signals()
    }

    pub fn stats(&self) -> CedStats {
        self.stats
    }
}

fn rgba_to_video(src: &RgbaFrame, out: &mut VideoFrame) {
    for (o, px) in out.data.chunks_exact_mut(3).zip(src.data.chunks_exact(4)) {
        for c in 0..3 {
            o[c] = px[c] as f32 / 255.0;
        }
    }
}
