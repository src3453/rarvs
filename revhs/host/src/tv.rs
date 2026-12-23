//! テレビ。ビデオ入力ではデッキの出力を、チャンネルではアンテナの信号を受ける。
//!
//! 放送も、番組をコアの RF 経路に通して受信する。何も来ていないチャンネルは、雑音だけを復調した砂嵐になる。

use crate::media::{FIELD_RATE, HEIGHT, Reel, WIDTH, sample_at};
use crate::programs;
use rarvs_fx::audio::AudioProcessor;
use rarvs_ntsc::params::{AudioMode, Params, RfParams, RfPlacement};
use rarvs_ntsc::{Pipeline, RgbFrame, RgbaFrame};
use rarvs_tape::deck::LineSource;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHANNELS: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TvButton {
    Power,
    Input,
    ChUp,
    ChDown,
    VolUp,
    VolDown,
    Mute,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct TvStatus {
    pub power: bool,
    /// ビデオ入力を映している
    pub video: bool,
    pub channel: u8,
    pub volume: u8,
    pub mute: bool,
}

/// 放送している局: (チャンネル, 番組, 受信レベル [dB], 雑音 [IRE], ゴースト)
const STATIONS: [(u8, &str, f32, f32, f32); 4] =
    [(1, "weather", 0.0, 2.5, 0.10), (4, "highway", -10.0, 3.0, 0.22), (8, "aquarium", -4.0, 2.5, -0.16), (10, "bars", -17.0, 3.0, 0.08)];

struct Air {
    channel: u8,
    pipeline: Pipeline,
    audio: AudioProcessor,
    reel: Option<Reel>,
    /// 合わせた瞬間に放送していたところ [トラック]
    start: i64,
}

pub struct Tv {
    pub status: TvStatus,
    air: Option<Air>,
    frame: RgbFrame,
    osd: Option<(String, u32)>,
}

impl Tv {
    pub fn new() -> Self {
        Self {
            status: TvStatus { power: false, video: true, channel: 1, volume: 14, mute: false },
            air: None,
            frame: RgbFrame::new(WIDTH, HEIGHT),
            osd: None,
        }
    }

    pub fn press(&mut self, b: TvButton) {
        let s = &mut self.status;
        if b == TvButton::Power {
            s.power = !s.power;
            self.osd = None;
            return;
        }
        if !s.power {
            return;
        }
        match b {
            TvButton::Input => s.video = !s.video,
            TvButton::ChUp | TvButton::ChDown => {
                // ビデオ入力から押したときは、前に見ていたチャンネルに戻る
                if !std::mem::take(&mut s.video) {
                    let step = if b == TvButton::ChUp { 0 } else { CHANNELS - 2 };
                    s.channel = (s.channel + step) % CHANNELS + 1;
                }
            }
            TvButton::VolUp => (s.volume, s.mute) = ((s.volume + 1).min(30), false),
            TvButton::VolDown => (s.volume, s.mute) = (s.volume.saturating_sub(1), false),
            TvButton::Mute => s.mute = !s.mute,
            TvButton::Power => {}
        }
        let s = self.status;
        let text = match b {
            TvButton::Input | TvButton::ChUp | TvButton::ChDown if s.video => "VIDEO".to_owned(),
            TvButton::Input | TvButton::ChUp | TvButton::ChDown => format!("{}", s.channel),
            _ if s.mute => "MUTE".to_owned(),
            _ => format!("VOL {:2}", s.volume),
        };
        self.osd = Some((text, 150));
    }

    /// テレビが自分で重ねる文字 (右上)。ビデオ入力ではデッキの出力の後に描けないので、画面側で描く
    pub fn osd(&self) -> Option<&str> {
        self.osd.as_ref().map(|o| o.0.as_str())
    }

    pub fn step(&mut self) {
        if let Some((_, left)) = &mut self.osd {
            *left -= 1;
            if *left == 0 {
                self.osd = None;
            }
        }
        let want = (self.status.power && !self.status.video).then_some(self.status.channel);
        if self.air.as_ref().map(|a| a.channel) != want {
            self.air = want.map(tune);
        }
    }

    /// 受信した映像と音声。ビデオ入力なら None
    pub fn receive(&mut self, sound: &mut [f32]) -> Option<&RgbaFrame> {
        let air = self.air.as_mut()?;
        sound.fill(0.0);
        match &mut air.reel {
            Some(reel) => {
                let track = (air.start + air.pipeline.field_index() as i64) % reel.recorded_tracks();
                let lines: Vec<_> = (0..HEIGHT).map(|line| Some(LineSource { track, line })).collect();
                reel.compose(&lines, &mut self.frame);
                reel.audio(sample_at(track as f64), sound);
            }
            None => self.frame.data.fill(0),
        }
        air.audio.process(sound);
        if air.reel.is_none() {
            // 局がないときの FM 検波の雑音は、そのままでは大きすぎる
            sound.iter_mut().for_each(|v| *v = (*v * 0.35).clamp(-0.4, 0.4));
        }
        Some(air.pipeline.process_field(&self.frame))
    }
}

fn tune(channel: u8) -> Air {
    let station = STATIONS.iter().find(|s| s.0 == channel);
    let mut p = Params { seed: channel as u64 * 7717, ..Params::default() };
    p.tape.enabled = false;
    p.audio.mode = AudioMode::Linear;
    p.audio.hiss_db = -90.0;
    p.audio.wow_pct = 0.0;
    p.audio.flutter_pct = 0.0;
    p.audio.dropout_rate = 0.0;
    let (level, snow, ghost) = station.map_or((-58.0, 3.0, 0.0), |s| (s.2, s.3, s.4));
    p.rf = RfParams {
        enabled: true,
        placement: RfPlacement::AfterTape,
        snow_ire: snow,
        ghost_delay_us: 1.4,
        ghost_gain: ghost,
        agc_enabled: true,
        signal_db: level,
        flutter_db: if station.is_some() { 1.5 } else { 0.0 },
        flutter_hz: 0.6,
        sound_beat: 0.05,
        ..RfParams::default()
    };
    let audio = AudioProcessor::new(&p.audio, &p.audio_env(), 48_000);
    let reel = station.and_then(|s| programs::by_name(s.1)).map(Reel::program);
    // 放送は、見ていないあいだも時刻どおりに進んでいる
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let start = reel.as_ref().map_or(0, |r| (now * FIELD_RATE) as i64 % r.recorded_tracks());
    Air { channel, pipeline: Pipeline::new(p), audio, reel, start }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_wrap_around() {
        let mut tv = Tv::new();
        tv.press(TvButton::ChUp);
        assert!(tv.status.video, "電源が切れていれば何も起きない");
        tv.press(TvButton::Power);
        tv.press(TvButton::ChDown);
        assert_eq!((tv.status.video, tv.status.channel), (false, 1));
        tv.press(TvButton::ChDown);
        assert_eq!(tv.status.channel, 12);
        tv.press(TvButton::ChUp);
        assert_eq!(tv.status.channel, 1);
        tv.press(TvButton::ChUp);
        assert_eq!(tv.status.channel, 2);
    }
}
