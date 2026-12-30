//! 受信機の操作と進行。[`Tuner::field`] を 1 フィールド (1/59.94 秒) に 1 回呼ぶ。

use rarvs_composite::frame::RgbaFrame;
use rarvs_composite::teletext::{TeletextDecoder, render_screen};
use rarvs_jtes::code::{self, Area, Cue, Screen};
use rarvs_jtes::sound::Sound;

use crate::source::Received;
use crate::synth::{Profile, Synth};

/// フィールド周波数 (NTSC)
pub const FIELD_RATE: (u32, u32) = (60_000, 1001);

/// 番組番号のけた数
const DIGITS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// 番組番号の数字。3 けた揃うと、その番組を選ぶ
    Digit(u8),
    NextPage,
    PreviousPage,
    /// 総目次 (番組 000)
    Index,
    /// コンシールの解除と、元に戻す操作
    Reveal,
    /// 今のページの付加音を初めから鳴らす
    Replay,
    /// 付加音を止める
    Silence,
}

pub struct Tuner {
    decoder: TeletextDecoder,
    synth: Synth,
    profile: Profile,
    output_rate: u32,
    /// 入力の途中の番組番号
    entry: String,
    /// 表示中のページの内容 ([`rarvs_jtes::program::Receiver::epoch`])
    epoch: Option<u64>,
    sounds: Vec<Sound>,
    /// 画面からの付加音の指示 (フィールド, 指示) と、次に行うもの
    cues: Vec<(u32, Cue)>,
    next_cue: usize,
    /// ページを表示してからのフィールド数
    elapsed: u32,
    fields: u64,
    samples: u64,
}

impl Tuner {
    pub fn new(profile: Profile, output_rate: u32) -> Self {
        let mut t = Tuner {
            decoder: TeletextDecoder::default(),
            synth: Synth::new(profile, output_rate),
            profile,
            output_rate,
            entry: String::new(),
            epoch: None,
            sounds: Vec::new(),
            cues: Vec::new(),
            next_cue: 0,
            elapsed: 0,
            fields: 0,
            samples: 0,
        };
        t.select(0, 1);
        t
    }

    /// マガジン 0 の番組とページを選ぶ。TU-TX100 も番組番号をマガジン 0 で探す
    pub fn select(&mut self, program: u16, page: u8) {
        self.entry.clear();
        self.decoder.receiver.set_reveal(0);
        self.decoder.receiver.select(0, program, page);
    }

    /// 文字の書体 ([`TeletextDecoder::set_font`])
    pub fn set_font(&mut self, name: &str) {
        self.decoder.set_font(name);
    }

    pub fn key(&mut self, key: Key) {
        let (_, program, page) = self.decoder.receiver.selected();
        match key {
            Key::Digit(d) => {
                self.entry.push(char::from(b'0' + d.min(9)));
                if self.entry.len() == DIGITS {
                    let program = self.entry.parse().unwrap_or(0);
                    self.select(program, 1);
                }
            }
            Key::NextPage | Key::PreviousPage => {
                let Some(last) = self.last_page() else { return };
                let page = match key {
                    Key::NextPage if page >= last => 1,
                    Key::NextPage => page + 1,
                    _ if page <= 1 => last,
                    _ => page - 1,
                };
                self.select(program, page);
            }
            Key::Index => self.select(0, 1),
            Key::Reveal => {
                let r = &mut self.decoder.receiver;
                r.set_reveal(if r.reveal() == 0 { 1 } else { 0 });
            }
            Key::Replay => self.epoch = None,
            Key::Silence => {
                self.synth.stop();
                self.next_cue = self.cues.len();
            }
        }
    }

    /// 番組データヘッダのページ総数。まだなら、受けたページの最後
    fn last_page(&self) -> Option<u8> {
        let r = &self.decoder.receiver;
        r.total_pages().filter(|&n| n > 0).or_else(|| r.page_numbers().last().copied())
    }

    /// 選んだページを受けて表示しているか
    pub fn showing(&self) -> bool {
        let r = &self.decoder.receiver;
        r.page_numbers().contains(&r.selected().2)
    }

    /// 入力中・受信中を含む、今の状態の 1 行の説明
    pub fn status(&self) -> String {
        let r = &self.decoder.receiver;
        let (_, program, page) = r.selected();
        let total = self.last_page().map_or("--".into(), |n| format!("{n:02}"));
        let state = match (self.entry.is_empty(), self.showing()) {
            (false, _) => format!("番組 {:-<3}", self.entry),
            (true, true) => format!("番組 {program:03}  {page:02}/{total}"),
            (true, false) => format!("番組 {program:03}-{page:02} をさがしています"),
        };
        format!("{state}  訂正 {} ビット  CRC 誤り {}", r.stats.corrected_bits, r.stats.crc_errors)
    }

    pub fn sounds(&self) -> &[Sound] {
        &self.sounds
    }

    /// 1 フィールドぶん進め、その間の音 (モノラル) を返す
    pub fn field(&mut self, packets: impl IntoIterator<Item = Received>) -> Vec<f32> {
        self.decoder.feed(packets.into_iter().flatten());
        let r = &self.decoder.receiver;
        if self.epoch != Some(r.epoch()) {
            self.epoch = Some(r.epoch());
            self.start_page();
        }
        while let Some(&(at, cue)) = self.cues.get(self.next_cue).filter(|c| c.0 <= self.elapsed) {
            debug_assert!(at <= self.elapsed);
            self.next_cue += 1;
            match cue {
                Cue::Stop => self.synth.stop(),
                Cue::Start(n) => {
                    // 送られていない音番号なら、何もしない
                    if let Some(s) = self.sounds.iter().find(|s| s.number == Some(n)) {
                        self.synth.play(s, 0.0);
                    }
                }
            }
        }
        self.elapsed = self.elapsed.saturating_add(1);
        self.fields += 1;
        // 端数が溜まらないよう、通算の数から決める
        let end = self.fields * u64::from(self.output_rate) * u64::from(FIELD_RATE.1) / u64::from(FIELD_RATE.0);
        let mut out = vec![0.0; (end - self.samples) as usize];
        self.samples = end;
        self.synth.render(&mut out);
        out
    }

    /// ページが変わった: 前の音を止め、音番号のない付加音を始める
    fn start_page(&mut self) {
        let r = &self.decoder.receiver;
        self.sounds = r.sounds_with(self.profile.features);
        let delay = self.profile.start_delay_ms;
        let fields = |ms: f64| (ms * f64::from(FIELD_RATE.0) / f64::from(FIELD_RATE.1) / 1000.0).round() as u32;
        self.cues = r.cues().into_iter().map(|(t, c)| (fields(delay + f64::from(t) * 100.0), c)).collect();
        self.next_cue = 0;
        self.elapsed = 0;
        self.synth.stop();
        if let Some(s) = self.sounds.iter().find(|s| s.number.is_none()) {
            self.synth.play(s, delay);
        }
    }

    /// 画面を描く。受信中の文は TU-TX100 の表示にならう
    pub fn render(&self, frame: &mut RgbaFrame) {
        for p in frame.data.chunks_exact_mut(4) {
            p.copy_from_slice(&[0, 0, 0, 255]);
        }
        if self.showing() {
            self.decoder.render(frame, self.fields);
        }
        let program = self.decoder.receiver.selected().1;
        let text = match (self.entry.is_empty(), self.showing()) {
            (false, _) => format!("番組　{:-<3}", self.entry),
            (true, false) => format!("ビデオ　0/{program:03}#を\nさがしています。"),
            (true, true) => return,
        };
        let mut s = Screen::new(true);
        code::Decoder::new(&mut s, Area::Body).run(&code::encode(&format!("{{white}}{{bg:blue}}{text}")));
        render_screen(&s, frame, 0, self.decoder.font());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rarvs_jtes::{Packet, Service};
    use rarvs_jtes::program::{PageSpec, ProgramSpec, cycle};

    const RATE: u32 = 48_000;

    fn station(number: u16, pages: &[&str]) -> Vec<Received> {
        let page = |(i, b): (usize, &&str)| PageSpec { number: i as u8 + 1, header: "ヘッダ".into(), body: b.to_string() };
        let p = ProgramSpec { magazine: 0, number, superimpose: false, pages: pages.iter().enumerate().map(page).collect() };
        // 通し番号が周をまたいで続くよう、16 の倍数の長さにする
        let mut packets = cycle(&p, 60);
        packets.resize(packets.len().next_multiple_of(16), Packet::empty(Service::Mode1, 0));
        let number = |(i, p)| Some((Packet { continuity: (i % 16) as u8, ..p }, 0));
        packets.into_iter().enumerate().map(number).collect()
    }

    fn run(t: &mut Tuner, s: &[Received]) {
        for p in s.iter().chain(s) {
            t.field([p.clone()]);
        }
    }

    #[test]
    fn three_digits_select_a_program_and_pages_wrap() {
        let s = station(100, &["一", "二", "三"]);
        let mut t = Tuner::new(Profile::TU_TX100, RATE);
        for d in [1, 0, 0] {
            t.key(Key::Digit(d));
        }
        assert!(!t.showing());
        run(&mut t, &s);
        assert!(t.showing());
        let mut seen = Vec::new();
        for k in [Key::NextPage, Key::NextPage, Key::NextPage, Key::PreviousPage] {
            t.key(k);
            t.field([None]);
            seen.push(t.decoder.receiver.selected().2);
        }
        assert_eq!(seen, [2, 3, 1, 3]);
    }

    /// 音のサンプル数は、フィールドの端数を溜めずに時間と合う
    #[test]
    fn audio_keeps_time() {
        let mut t = Tuner::new(Profile::STANDARD, RATE);
        let n: usize = (0..600).map(|_| t.field([None]).len()).sum();
        assert_eq!(n, 480_480);
    }
}
